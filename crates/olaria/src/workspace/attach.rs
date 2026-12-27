//! Debugging programs that are already running (OLARIA-052).

use crate::views::editor::OutputSource;
use std::time::Duration;

use gpui_kit::{AppContext as _, Context, Window};
use olaria_core::{
    debug::reattach::Attached,
    support::processes::{self, Process},
};

use super::{Workspace, notify_error};

/// Interval between checks of a debugger that is letting go of a program.
const POLL: Duration = Duration::from_millis(20);

impl Workspace {
    pub(super) fn show_attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| editor.show_attach(window, cx));
        }
    }

    /// Debugs the process, which goes on when the debugging ends.
    pub(super) fn attach(
        &mut self,
        process: &Process,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(debugger) = self.debugger(cx) else { return };
        if debugger.read(cx).sessions().iter().any(|it| it.process == Some(process.id.into())) {
            return notify_error("Este processo já está sendo depurado.", window, cx);
        }
        let attached = Attached::from(process);
        self.attached = Some(attached.clone());
        let process = i64::from(process.id);
        cx.spawn_in(window, async move |this, cx| {
            if !Self::ensure_debugger(&this, &debugger, cx).await {
                return;
            }
            let tool = debugger.read_with(cx, |debugger, _| debugger.tool().clone());
            while tool.is_leaving() {
                cx.background_executor().timer(POLL).await;
            }
            this.update_in(cx, |this, window, cx| {
                let Some(editor) = this.editor().cloned() else { return };
                if !debugger.read(cx).is_active() {
                    this.run.has_stopped = false;
                }
                editor.update(cx, |editor, cx| editor.set_debugging(true, window, cx));
                let name = attached.name.clone();
                let started = debugger
                    .update(cx, |debugger, cx| debugger.attach_to(name.clone(), process, true, cx));
                if this.check_started(started, window, cx).is_some() {
                    this.log(
                        OutputSource::Debug,
                        format!("Depurador anexado ao processo [{process}] {name}"),
                        cx,
                    );
                }
                this.update_running(cx);
            })
            .ok();
        })
        .detach();
    }

    /// "Reanexar": the same program as the last time, even with another ID.
    pub(super) fn reattach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(attached) = self.attached.clone() else { return self.show_attach(window, cx) };
        cx.spawn_in(window, async move |this, cx| {
            let last = attached.clone();
            let finding =
                cx.background_spawn(async move { last.find(&processes::list()).cloned() });
            let found = finding.await;
            this.update_in(cx, |this, window, cx| match found {
                Some(process) => this.attach(&process, window, cx),
                None => {
                    let message = format!("{} não está em execução.", attached.name);
                    notify_error(message, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// "Desanexar Tudo": the programs go on without the debugger.
    pub(super) fn detach_all(&mut self, cx: &mut Context<Self>) {
        if let Some(debugger) = self.debugger(cx) {
            debugger.update(cx, |debugger, cx| debugger.detach(cx));
        }
    }

    /// Ends only the program in the "Local de Depuração" bar.
    pub(super) fn stop_current(&mut self, cx: &mut Context<Self>) {
        if let Some(debugger) = self.debugger(cx) {
            debugger.update(cx, |debugger, cx| {
                if let Some(session) = debugger.session().map(|session| session.id) {
                    debugger.stop_session(session, cx);
                }
            });
        }
    }
}
