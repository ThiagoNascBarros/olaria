//! Commands of the breakpoints (OLARIA-050).

use std::path::PathBuf;

use gpui_kit::{AppContext as _, Context, PathPromptOptions, Window};
use olaria_core::debug::{breakpoint::Breakpoint, exchange};

use super::{Workspace, debug::write_text, notify_error};
use crate::{actions::BreakpointCommand, views::editor::BreakpointsEvent};

impl Workspace {
    /// Acts on the breakpoint of the cursor's line.
    pub(super) fn change_breakpoint_here(
        &mut self,
        command: BreakpointCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, line)) = self.cursor_line(cx) {
            self.change_breakpoint(line, command, window, cx);
        }
    }

    /// Acts on the breakpoint of a line of the active tab, 0-based.
    pub(super) fn change_breakpoint(
        &mut self,
        line: usize,
        command: BreakpointCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(editor), Some(debugger)) = (self.editor().cloned(), self.debugger(cx)) else {
            return;
        };
        let Some(panel) = editor.read(cx).active().cloned() else { return };
        let path = panel.read(cx).document().path().to_path_buf();
        if path.extension().is_none_or(|extension| extension != "cs") {
            return;
        }
        let find = |cx: &Context<Self>| debugger.read(cx).breakpoint_at(&path, line).cloned();
        match command {
            BreakpointCommand::Toggle => {
                debugger.update(cx, |debugger, cx| debugger.toggle_breakpoint(&path, line, cx));
            }
            BreakpointCommand::Enable => {
                debugger.update(cx, |debugger, cx| debugger.toggle_enabled(&path, line, cx));
            }
            BreakpointCommand::Settings => {
                if find(cx).is_none() {
                    debugger.update(cx, |debugger, cx| debugger.toggle_breakpoint(&path, line, cx));
                }
                let Some(point) = find(cx) else { return };
                panel.update(cx, |panel, cx| {
                    panel.show_breakpoint_settings(&debugger, &point, window, cx);
                });
            }
            BreakpointCommand::Labels => {
                let Some(point) = find(cx) else { return };
                let list = editor.update(cx, |editor, cx| editor.show_breakpoints(window, cx));
                if let Some(list) = list {
                    list.update(cx, |list, cx| list.edit_labels(point.id, window, cx));
                }
            }
        }
    }

    pub(super) fn new_function_breakpoint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let list = editor.update(cx, |editor, cx| editor.show_breakpoints(window, cx));
        if let Some(list) = list {
            list.update(cx, |list, cx| list.add_function(window, cx));
        }
    }

    pub(super) fn delete_all_breakpoints(&mut self, cx: &mut Context<Self>) {
        if let Some(debugger) = self.debugger(cx) {
            debugger.update(cx, |debugger, cx| debugger.clear_breakpoints(cx));
        }
    }

    pub(super) fn on_breakpoints_event(
        &mut self,
        event: &BreakpointsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            BreakpointsEvent::Export => self.export_breakpoints(window, cx),
            BreakpointsEvent::Import => self.import_breakpoints(window, cx),
            BreakpointsEvent::Open(..) => {}
        }
    }

    fn export_breakpoints(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let solution = editor.read(cx).solution();
        let name = format!("{}.{}", solution.name, exchange::EXTENSION);
        let picking = cx.prompt_for_new_path(&solution.root, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = picking.await else { return };
            this.update_in(cx, |this, window, cx| this.export_breakpoints_to(path, window, cx))
                .ok();
        })
        .detach();
    }

    pub fn export_breakpoints_to(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(editor), Some(debugger)) = (self.editor(), self.debugger(cx)) else { return };
        let root = &editor.read(cx).solution().root;
        let text = exchange::export(debugger.read(cx).breakpoints(), root);
        let writing = cx.background_spawn(async move { write_text(&path, &text) });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(error) = writing.await {
                let message = format!("Não foi possível exportar: {error}");
                cx.update(|window, cx| notify_error(message, window, cx)).ok();
            }
        })
        .detach();
    }

    fn import_breakpoints(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picking = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Importar".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picking.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update_in(cx, |this, window, cx| this.import_breakpoints_from(path, window, cx))
                .ok();
        })
        .detach();
    }

    pub fn import_breakpoints_from(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(editor), Some(debugger)) = (self.editor(), self.debugger(cx)) else { return };
        let root = editor.read(cx).solution().root.clone();
        let reading = cx.background_spawn(async move { read_points(&path, &root) });
        cx.spawn_in(window, async move |_, cx| match reading.await {
            Ok(points) => {
                debugger.update(cx, |debugger, cx| debugger.import_breakpoints(points, cx))
            }
            Err(error) => {
                let message = format!("Não foi possível importar: {error}");
                cx.update(|window, cx| notify_error(message, window, cx)).ok();
            }
        })
        .detach();
    }
}

fn read_points(path: &std::path::Path, root: &std::path::Path) -> Result<Vec<Breakpoint>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    exchange::import(&text, root)
}
