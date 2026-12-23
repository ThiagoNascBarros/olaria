//! "Recarga Dinâmica": the changes to the code reach the program that is being debugged.

use gpui_kit::{Context, SharedString};
use olaria_core::debug::hot_reload::{APPLY, App, HOLD, Sources};
use serde_json::{Value, json};

use super::{Changed, Debugger, DebuggerEvent, Session, SessionId, client::request};

impl Session {
    pub(super) fn hold_changes(&self, hold: bool, cx: &mut Context<Debugger>) {
        Debugger::report(request(&self.client, HOLD, json!({"hold": hold})), cx);
    }
}

impl Debugger {
    /// Debugs a program that `dotnet watch` started and that waits for the debugger.
    pub fn start_hot(
        &mut self,
        name: impl Into<SharedString>,
        app: App,
        sources: Sources,
        cx: &mut Context<Self>,
    ) -> Result<SessionId, String> {
        let arguments = json!({
            "processId": app.process, "justMyCode": self.options.just_my_code,
            "enableStepFiltering": self.options.skip_properties,
        });
        let process = app.process;
        let id = self.begin(
            name.into(),
            "attach",
            arguments,
            |tool, on_event| tool.start_changing(app, sources, on_event),
            cx,
        )?;
        let holds = !self.options.apply_on_save;
        if let Some(session) = self.sessions.iter_mut().find(|session| session.id == id) {
            session.process = Some(process);
            session.is_hot = true;
            if holds {
                session.hold_changes(true, cx);
            }
        }
        Ok(id)
    }

    /// Whether the changes reach some program.
    pub fn is_hot(&self) -> bool {
        self.sessions.iter().any(|session| session.is_hot)
    }

    /// Applies the changes that were kept, or the one that is being saved.
    pub fn apply_changes(&self, cx: &mut Context<Self>) {
        for session in self.sessions.iter().filter(|session| session.is_hot) {
            Self::report(request(&session.client, APPLY, json!({})), cx);
        }
    }

    pub(super) fn on_change(&mut self, id: SessionId, body: &Value, cx: &mut Context<Self>) {
        let is_stopped = self.sessions.iter().any(|it| it.id == id && it.is_stopped());
        let files = body["files"].as_array().into_iter().flatten();
        let changed = Changed {
            error: body["error"].as_str().map(str::to_owned),
            files: files.filter_map(|file| Some(file.as_str()?.to_owned())).collect(),
            milliseconds: body["milliseconds"].as_u64().unwrap_or_default(),
            is_stopped,
        };
        if changed.error.is_none() {
            // The breakpoints go to the new code, at the lines where the editor has them now.
            for target in self.targets() {
                self.send_to(id, &target, cx);
            }
        }
        cx.emit(DebuggerEvent::Changed(changed));
    }
}
