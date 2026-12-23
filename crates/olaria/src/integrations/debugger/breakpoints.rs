//! The breakpoints: changing them, following the edits of the code and telling the debugger.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use gpui_kit::Context;
use olaria_core::{
    debug::{
        breakpoint::{Breakpoint, BreakpointId, line_after_edit},
        dap::DapClient,
    },
    protocol::rpc::RpcError,
};
use serde_json::{Value, json};

use super::{Debugger, Destination, SessionId, client::request};

/// The debugger takes the breakpoints of a whole file, or of every function, at once.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Target {
    File(PathBuf),
    Functions,
}

impl Target {
    fn of(point: &Breakpoint) -> Self {
        match point.function {
            Some(_) => Self::Functions,
            None => Self::File(point.path.clone()),
        }
    }
}

impl Debugger {
    pub fn breakpoints(&self) -> &[Breakpoint] {
        &self.breakpoints
    }

    pub fn set_breakpoints(&mut self, breakpoints: Vec<Breakpoint>, cx: &mut Context<Self>) {
        self.breakpoints = breakpoints;
        self.number_points();
        cx.notify();
    }

    /// Gives a number to the ones that have none, as those of an older session.
    fn number_points(&mut self) {
        let mut last = self.breakpoints.iter().map(|point| point.id).max().unwrap_or_default();
        for point in self.breakpoints.iter_mut().filter(|point| point.id == 0) {
            last += 1;
            point.id = last;
        }
    }

    pub fn breakpoint(&self, id: BreakpointId) -> Option<&Breakpoint> {
        self.breakpoints.iter().find(|point| point.id == id)
    }

    pub fn breakpoint_at(&self, path: &Path, line: usize) -> Option<&Breakpoint> {
        self.breakpoints.iter().find(|point| point.line == line && point.path == path)
    }

    /// Changes the settings of a breakpoint.
    pub fn change_breakpoint(
        &mut self,
        id: BreakpointId,
        change: impl FnOnce(&mut Breakpoint),
        cx: &mut Context<Self>,
    ) {
        let Some(point) = self.breakpoints.iter_mut().find(|point| point.id == id) else { return };
        let before = point.clone();
        change(point);
        let after = point.clone();
        if before == after {
            return;
        }
        if before.sent_condition() != after.sent_condition() || before.enabled != after.enabled {
            self.send_point(&after, cx);
        }
        cx.notify();
    }

    pub fn remove_breakpoint(&mut self, id: BreakpointId, cx: &mut Context<Self>) {
        let Some(at) = self.breakpoints.iter().position(|point| point.id == id) else { return };
        let gone = self.breakpoints.remove(at);
        self.release_dependents();
        self.send_point(&gone, cx);
        cx.notify();
    }

    /// The ones that waited for a breakpoint that is gone would never stop.
    fn release_dependents(&mut self) {
        let ids: HashSet<_> = self.breakpoints.iter().map(|point| point.id).collect();
        for point in &mut self.breakpoints {
            point.after = point.after.filter(|other| ids.contains(other));
        }
    }

    pub fn clear_breakpoints(&mut self, cx: &mut Context<Self>) {
        let gone = std::mem::take(&mut self.breakpoints);
        self.send_all(&gone, cx);
        cx.notify();
    }

    pub fn enable_all(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.breakpoints.iter_mut().for_each(|point| point.enabled = enabled);
        self.send_all(&self.breakpoints.clone(), cx);
        cx.notify();
    }

    /// Stops at the start of the functions with this name.
    pub fn add_function_breakpoint(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.trim();
        let is_there = self.breakpoints.iter().any(|point| point.function.as_deref() == Some(name));
        if name.is_empty() || is_there {
            return;
        }
        let point = Breakpoint::of_function(name);
        // In front, where its name was typed.
        self.breakpoints.insert(0, point.clone());
        self.number_points();
        self.send_point(&point, cx);
        cx.notify();
    }

    /// Adds breakpoints read from a file, in place of the ones on the same lines.
    pub fn import_breakpoints(&mut self, read: Vec<Breakpoint>, cx: &mut Context<Self>) {
        let last = self.breakpoints.iter().map(|point| point.id).max().unwrap_or_default();
        // The numbers of the file may be in use here.
        let renumbered = |id: BreakpointId| id + last;
        for point in &read {
            self.breakpoints.retain(|old| {
                (&old.path, old.line, &old.function) != (&point.path, point.line, &point.function)
            });
        }
        self.breakpoints.extend(read.iter().map(|point| Breakpoint {
            id: if point.id == 0 { 0 } else { renumbered(point.id) },
            after: point.after.map(renumbered),
            ..point.clone()
        }));
        self.number_points();
        self.release_dependents();
        self.breakpoints.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        self.send_all(&read, cx);
        cx.notify();
    }

    /// How many times the program of the panels reached it.
    pub fn hits(&self, id: BreakpointId) -> u64 {
        self.session().map(|session| session.hits.count(id)).unwrap_or_default()
    }

    pub fn reset_hits(&mut self, id: BreakpointId, cx: &mut Context<Self>) {
        self.sessions.iter_mut().for_each(|session| session.hits.reset(id));
        cx.notify();
    }

    /// Whether no program being debugged has code where the breakpoint is.
    pub fn is_unbound(&self, point: &Breakpoint) -> bool {
        let is_bound = |session: &super::Session| session.lines.contains_key(&point.id);
        point.enabled && self.is_active() && !self.sessions.iter().any(is_bound)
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
        self.release_dependents();
        for path in gone {
            self.send_breakpoints(&path, cx);
        }
        cx.notify();
    }

    pub fn toggle_breakpoint(&mut self, path: &Path, line: usize, cx: &mut Context<Self>) {
        let before = self.breakpoints.len();
        self.breakpoints.retain(|point| !(point.line == line && point.path == path));
        if self.breakpoints.len() == before {
            self.breakpoints.push(Breakpoint::at(path, line));
            self.number_points();
            self.breakpoints.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        }
        self.release_dependents();
        self.send_breakpoints(path, cx);
        cx.notify();
    }

    /// "Desabilitar ponto": it stays there, without stopping.
    pub fn toggle_enabled(&mut self, path: &Path, line: usize, cx: &mut Context<Self>) {
        if let Some(id) = self.breakpoint_at(path, line).map(|point| point.id) {
            self.change_breakpoint(id, |point| point.enabled = !point.enabled, cx);
        }
    }

    /// Every place with a breakpoint, as the debugger is told about them.
    pub(super) fn targets(&self) -> Vec<Target> {
        let mut targets: Vec<_> = self.breakpoints.iter().map(Target::of).collect();
        targets.sort();
        targets.dedup();
        targets
    }

    fn send_all(&self, points: &[Breakpoint], cx: &mut Context<Self>) {
        let mut targets: Vec<_> = points.iter().map(Target::of).collect();
        targets.sort();
        targets.dedup();
        for target in &targets {
            self.send(target, cx);
        }
    }

    fn send_point(&self, point: &Breakpoint, cx: &mut Context<Self>) {
        self.send(&Target::of(point), cx);
    }

    fn send_breakpoints(&self, path: &Path, cx: &mut Context<Self>) {
        self.send(&Target::File(path.to_path_buf()), cx);
    }

    fn send(&self, target: &Target, cx: &mut Context<Self>) {
        for session in &self.sessions {
            self.send_to(session.id, target, cx);
        }
    }

    /// Only to one program.
    pub(super) fn send_to(&self, id: SessionId, target: &Target, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.iter().find(|session| session.id == id) {
            let going = session.destination.as_ref();
            Self::report(self.place_points(id, &session.client, going, target, cx), cx);
        }
    }

    /// Tells the debugger about the breakpoints of a file, or of the functions, and keeps the
    /// numbers it gives them.
    pub(super) fn place_points(
        &self,
        session: SessionId,
        client: &DapClient,
        going: Option<&Destination>,
        target: &Target,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = Result<Value, RpcError>> + use<> {
        let mut points: Vec<_> = self
            .breakpoints
            .iter()
            .filter(|point| point.enabled && Target::of(point) == *target)
            .cloned()
            .collect();
        if let Some(going) = going {
            going.adjust(target, &mut points);
        }
        // netcoredbg rejects a null condition, but accepts an empty one.
        let (command, arguments) = match target {
            Target::File(path) => {
                let point = |it: &Breakpoint| json!({"line": it.line + 1, "condition": it.sent_condition()});
                let points: Vec<_> = points.iter().map(point).collect();
                let arguments = json!({"source": {"path": path}, "breakpoints": points});
                ("setBreakpoints", arguments)
            }
            Target::Functions => {
                let point = |it: &Breakpoint| json!({"name": it.function, "condition": it.sent_condition()});
                let points: Vec<_> = points.iter().map(point).collect();
                ("setFunctionBreakpoints", json!({"breakpoints": points}))
            }
        };
        let sending = request(client, command, arguments);
        let this = cx.weak_entity();
        let mut cx = cx.to_async();
        async move {
            let body = sending.await?;
            this.update(&mut cx, |this, cx| {
                let answers = body["breakpoints"].as_array().into_iter().flatten();
                let Some(session) = this.sessions.iter_mut().find(|it| it.id == session) else {
                    return;
                };
                for (point, answer) in points.iter().zip(answers) {
                    let Some(number) = answer["id"].as_i64() else { continue };
                    session.numbers.insert(number, point.id);
                    session.bind(answer);
                }
                cx.notify();
            })
            .ok();
            Ok(body)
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
                let same = (&next.path, next.line) == (&kept.path, kept.line)
                    && next.function == kept.function;
                // The one with settings is worth more.
                if same && kept.is_simple() && kept.condition.is_none() {
                    std::mem::swap(next, kept);
                }
                same
            });
            self.release_dependents();
            cx.notify();
        }
    }
}
