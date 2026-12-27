//! Commands that take the program to a line (OLARIA-051).

use crate::views::editor::OutputSource;
use gpui_kit::{Context, Window};
use olaria_core::{config::settings::DebuggerOptions, debug::step_targets::executable_lines};

use super::{Workspace, notify_error};
use crate::integrations::debugger::{Destination, Trip};

impl Workspace {
    pub(super) fn run_to_cursor(
        &mut self,
        trip: Trip,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, line)) = self.cursor_line(cx) {
            self.run_to_line(line, trip, window, cx);
        }
    }

    /// Goes on, or starts the program, until a line of the active tab, 0-based.
    pub(super) fn run_to_line(
        &mut self,
        line: usize,
        trip: Trip,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(editor), Some(debugger)) = (self.editor(), self.debugger(cx)) else { return };
        let Some(panel) = editor.read(cx).active() else { return };
        let panel = panel.read(cx);
        let path = panel.document().path().to_path_buf();
        let is_code = path.extension().is_some_and(|extension| extension == "cs");
        let text = panel.editor().read(cx).text().to_string();
        if !is_code || !executable_lines(&text).contains(&line) {
            return notify_error("Esta linha não tem código para executar.", window, cx);
        }
        let is_running = debugger.read(cx).is_active() && debugger.read(cx).stopped().is_none();
        if is_running {
            let message = "O programa está em execução. Interrompa antes de escolher a linha.";
            return notify_error(message, window, cx);
        }
        let destination = Destination { path, line, trip };
        debugger.update(cx, |debugger, cx| debugger.run_to(destination, cx));
        if !debugger.read(cx).is_active() {
            self.debug(window, cx);
        }
    }

    /// "Entrar em Específico": goes into one of the calls of the current line.
    pub(super) fn step_into_call(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(debugger) = self.debugger(cx) else { return };
        let (Some((name, place)), Some((path, _))) =
            (debugger.read(cx).calls().get(index).cloned(), debugger.read(cx).location())
        else {
            return;
        };
        let language = self.language.as_ref().map(|(language, _)| language.read(cx));
        let Some(finding) = language.and_then(|language| language.definition_of((path, place)))
        else {
            return notify_error("Aguarde o C# ficar pronto para entrar na chamada.", window, cx);
        };
        cx.spawn_in(window, async move |_, cx| {
            let found = finding.await.unwrap_or_default();
            let own = found.into_iter().find(|target| target.path.is_file());
            cx.update(|window, cx| match own {
                Some(target) => {
                    let line = target.range.start.0 as usize;
                    let destination = Destination { path: target.path, line, trip: Trip::StepInto };
                    debugger.update(cx, |debugger, cx| debugger.run_to(destination, cx));
                }
                None => {
                    let message = format!("{name} é código externo, sem o fonte para entrar.");
                    notify_error(message, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn toggle_debugger_option(
        &mut self,
        option: fn(&mut DebuggerOptions) -> &mut bool,
        needs_restart: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_settings(
            |settings| {
                let value = option(&mut settings.debugger);
                *value = !*value;
            },
            window,
            cx,
        );
        let is_active = self.debugger(cx).is_some_and(|debugger| debugger.read(cx).is_active());
        if needs_restart && is_active {
            self.log(OutputSource::Debug, "A opção vale a partir da próxima depuração.", cx);
        }
    }
}
