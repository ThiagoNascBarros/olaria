//! The breakpoints: changing them, following the edits of the code and telling the debugger.

use std::path::{Path, PathBuf};

use gpui_kit::Context;
use olaria_core::debug::breakpoint::{Breakpoint, line_after_edit};
use serde_json::{Value, json};

use super::{Debugger, DebuggerEvent, client::request};

impl Debugger {
    pub fn breakpoints(&self) -> &[Breakpoint] {
        &self.breakpoints
    }

    pub fn set_breakpoints(&mut self, breakpoints: Vec<Breakpoint>, cx: &mut Context<Self>) {
        self.breakpoints = breakpoints;
        cx.notify();
    }

    /// Moves the breakpoints of `from`, or of files inside it, to the same place in `to`.
    pub fn remap_paths(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let mut moved = Vec::new();
        for point in &mut self.breakpoints {
            if let Some(new) = olaria_core::files::remap(&point.path, from, to) {
                moved.push(std::mem::replace(&mut point.path, new.clone()));
                moved.push(new);
            }
        }
        for pin in &mut self.pins {
            if let Some(new) = olaria_core::files::remap(&pin.tip.path, from, to) {
                pin.tip.path = new;
            }
        }
        if moved.is_empty() {
            return cx.notify();
        }
        self.breakpoints.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        moved.sort();
        moved.dedup();
        // The old paths are sent empty, so the program being debugged forgets them.
        for path in &moved {
            self.send_breakpoints(path, cx);
        }
        cx.notify();
    }

    /// Drops the breakpoints of a deleted file, or of the files in a deleted folder.
    pub fn forget_under(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.pins.retain(|pin| !pin.tip.path.starts_with(path));
        let gone: Vec<PathBuf> = self
            .breakpoints
            .iter()
            .filter(|point| point.path.starts_with(path))
            .map(|point| point.path.clone())
            .collect();
        if gone.is_empty() {
            return;
        }
        self.breakpoints.retain(|point| !point.path.starts_with(path));
        for path in gone {
            self.send_breakpoints(&path, cx);
        }
        cx.notify();
    }

    pub fn toggle_breakpoint(&mut self, path: &Path, line: usize, cx: &mut Context<Self>) {
        let before = self.breakpoints.len();
        self.breakpoints.retain(|point| !(point.line == line && point.path == path));
        if self.breakpoints.len() == before {
            self.breakpoints.push(Breakpoint { path: path.to_path_buf(), line, condition: None });
            self.breakpoints.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        }
        self.send_breakpoints(path, cx);
        cx.notify();
    }

    /// Sets when the line's breakpoint stops the program, creating it if needed.
    pub fn set_condition(
        &mut self,
        path: &Path,
        line: usize,
        condition: String,
        cx: &mut Context<Self>,
    ) {
        let position = |points: &[Breakpoint]| {
            points.iter().position(|point| point.line == line && point.path == path)
        };
        if position(&self.breakpoints).is_none() {
            self.toggle_breakpoint(path, line, cx);
        }
        if let Some(index) = position(&self.breakpoints) {
            self.breakpoints[index].condition = Some(condition).filter(|text| !text.is_empty());
        }
        self.send_breakpoints(path, cx);
        cx.notify();
    }

    pub fn condition(&self, path: &Path, line: usize) -> Option<&str> {
        let mut points = self.breakpoints.iter();
        points.find(|point| point.line == line && point.path == path)?.condition.as_deref()
    }

    pub(super) fn breakpoint_arguments(&self, path: &Path) -> Value {
        let points = self.breakpoints.iter().filter(|point| point.path == path);
        // netcoredbg rejects a null condition, but accepts an empty one.
        let condition = |point: &Breakpoint| point.condition.clone().unwrap_or_default();
        let points: Vec<_> = points
            .map(|point| json!({"line": point.line + 1, "condition": condition(point)}))
            .collect();
        json!({"source": {"path": path}, "breakpoints": points})
    }

    fn send_breakpoints(&self, path: &Path, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            let arguments = self.breakpoint_arguments(path);
            let sending = request(&session.client, "setBreakpoints", arguments);
            cx.spawn(async move |this, cx| {
                if let Err(error) = sending.await {
                    this.update(cx, |_, cx| cx.emit(DebuggerEvent::Log(error.to_string()))).ok();
                }
            })
            .detach();
        }
    }

    pub(super) fn follow_edit(
        &mut self,
        path: &Path,
        old: &str,
        new: &str,
        cx: &mut Context<Self>,
    ) {
        for pin in self.pins.iter_mut().filter(|pin| pin.tip.path == path) {
            pin.tip.line = line_after_edit(old, new, pin.tip.line);
        }
        let mut moved = false;
        for point in self.breakpoints.iter_mut().filter(|point| point.path == path) {
            let line = line_after_edit(old, new, point.line);
            moved |= line != point.line;
            point.line = line;
        }
        if moved {
            self.breakpoints.dedup_by(|next, kept| {
                let same = next.line == kept.line && next.path == kept.path;
                if same && kept.condition.is_none() {
                    kept.condition = next.condition.take();
                }
                same
            });
            cx.notify();
        }
    }
}
