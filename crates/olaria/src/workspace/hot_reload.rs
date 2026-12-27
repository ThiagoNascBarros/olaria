//! "Recarga Dinâmica" with the debugger (OLARIA-054): `dotnet watch` compiles each saved change and
//! the debugger applies it to the program.

use crate::views::editor::OutputSource;
use std::{
    path::Path,
    time::{Duration, Instant},
};

use gpui_kit::{AppContext as _, AsyncWindowContext, Context, Task, WeakEntity, Window};
use olaria_core::{
    debug::hot_reload::{App, Port, Sources},
    dotnet::watch_output::{Outcome, last_change},
    language::problem::{Problem, Severity},
};

use super::{
    Workspace, notify_error,
    run::{Program, Starting},
};
use crate::{integrations::debugger::Changed, views::editor::HotReloadNotice};

/// Interval between looks at what `dotnet watch` wrote.
const POLL: Duration = Duration::from_millis(300);
/// How long `dotnet watch` has to end a program that starts again.
const ENDING: Duration = Duration::from_secs(1);
/// How long `dotnet watch` takes, at most, to notice a saved file. It does not see the ones saved
/// while it still reads the project, right after the start.
const NOTICING: Duration = Duration::from_secs(4);
/// `Ctrl+R`, which restarts the program in `dotnet watch`.
const RESTART: &str = "\u{12}";
/// The first SDK whose `dotnet watch` says what the debugger needs.
const FIRST_SDK: u32 = 10;

/// What makes the changes reach a program. Dropping it closes the way.
pub(super) struct HotReload {
    /// Tells this one from the others.
    id: usize,
    starting: Starting,
    /// The changes whose result was already shown.
    seen: usize,
    /// How many changes `dotnet watch` noticed so far.
    noticed: usize,
    /// The last save that it did not notice yet, with how many it had noticed before.
    saved: Option<(Instant, usize)>,
    /// It missed a change: the program has old code.
    is_behind: bool,
    /// `dotnet watch` waits for an answer to start the program again.
    needs_restart: bool,
    is_restarting: bool,
    _port: Port,
    _watching: [Task<()>; 2],
}

impl HotReload {
    /// Whether the program ended to start again.
    pub fn is_restarting(&self) -> bool {
        self.is_restarting
    }
}

impl Workspace {
    /// Whether the SDK of the programs can do it. Otherwise says why not in "Saída".
    pub(super) async fn has_hot_reload(
        this: &WeakEntity<Self>,
        starting: &[Starting],
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let folders = starting.iter().filter_map(|it| Some(it.project.parent()?.to_path_buf()));
        let folders: Vec<_> = folders.collect();
        let checking = this.read_with(cx, |this, cx| {
            let dotnet = this.dotnet.clone();
            let is_outside = this.editor().is_some_and(|it| it.read(cx).run_choice().outside);
            cx.background_spawn(async move {
                let is_new =
                    |folder| dotnet.sdk_version(folder).is_ok_and(|it| it.major >= FIRST_SDK);
                match folders.iter().all(|folder| is_new(folder)) {
                    _ if is_outside => Some("só funciona no terminal da Olaria"),
                    true => None,
                    false => Some("precisa do SDK do .NET 10 ou mais novo"),
                }
            })
        });
        let Ok(checking) = checking else { return false };
        let Some(reason) = checking.await else { return true };
        let message = format!("A Recarga Dinâmica com o depurador {reason}. Iniciando sem ela.");
        this.update(cx, |this, cx| this.log(OutputSource::HotReload, message, cx)).ok();
        false
    }

    /// Starts a program that is already built with `dotnet watch`, which holds it for the debugger.
    pub(super) fn launch_hot(
        &mut self,
        starting: Starting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (sender, apps) = async_channel::unbounded();
        let port = match Port::open(move |app| {
            sender.try_send(app).ok();
        }) {
            Ok(port) => port,
            Err(error) => {
                let message = format!("Não foi possível iniciar a Recarga Dinâmica: {error}");
                return notify_error(message, window, cx);
            }
        };
        let mut command = self.dotnet_run(&starting, true, cx);
        // Without it, `dotnet watch` asks before restarting, and Olaria shows the question.
        command.environment.remove("DOTNET_WATCH_RESTART_ON_RUDE_EDIT");
        command.environment.extend([
            port.environment(),
            ("DOTNET_WATCH_SUPPRESS_EMOJIS".into(), "1".into()),
            // A build process that stayed behind would keep the port in its environment.
            ("MSBUILDDISABLENODEREUSE".into(), "1".into()),
        ]);
        let Some(terminal) = self.open_terminal(command, window, cx) else { return };
        self.run.next_outside += 1;
        let id = self.run.next_outside;
        let arriving = cx.spawn_in(window, async move |this, cx| {
            while let Ok(app) = apps.recv().await {
                let Ok(root) = this.read_with(cx, |this, cx| {
                    this.editor().map(|editor| editor.read(cx).solution().root.clone())
                }) else {
                    return;
                };
                let reading = async move { root.map(|root| Sources::read(&root)) };
                let sources = cx.background_spawn(reading).await.unwrap_or_default();
                this.update_in(cx, |this, window, cx| this.debug_hot(id, app, sources, window, cx))
                    .ok();
            }
        });
        let looking = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let goes_on =
                    this.update_in(cx, |this, window, cx| this.look_at_watch(id, window, cx));
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        });
        let hot = HotReload {
            id,
            starting,
            seen: 0,
            noticed: 0,
            saved: None,
            is_behind: false,
            needs_restart: false,
            is_restarting: false,
            _port: port,
            _watching: [arriving, looking],
        };
        let program = Program { terminal, session: None, detached: None, hot: Some(hot) };
        self.run.programs.push(program);
        self.update_running(cx);
    }

    fn hot_program(&mut self, id: usize) -> Option<&mut Program> {
        let mut programs = self.run.programs.iter_mut();
        programs.find(|program| program.hot.as_ref().is_some_and(|hot| hot.id == id))
    }

    /// The program is there, before its first line: the debugger goes in.
    fn debug_hot(
        &mut self,
        id: usize,
        app: App,
        sources: Sources,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(debugger), Some(editor)) = (self.debugger(cx), self.editor().cloned()) else {
            return;
        };
        let Some(program) = self.hot_program(id) else { return };
        let terminal = program.terminal.clone();
        let Some(hot) = &mut program.hot else { return };
        hot.is_restarting = false;
        let name = hot.starting.name();
        editor.update(cx, |editor, cx| {
            editor.set_debugging(true, window, cx);
            editor.show_terminal(&terminal, window, cx);
        });
        let started = debugger.update(cx, |it, cx| it.start_hot(name, app, sources, cx));
        let session = self.check_started(started, window, cx);
        if let Some(program) = self.hot_program(id) {
            program.session = session;
        }
        self.update_running(cx);
    }

    /// Shows what `dotnet watch` says about the last saved change. Returns `false` when it ended.
    fn look_at_watch(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(program) = self.hot_program(id) else { return false };
        let (changes, outcome) = last_change(&program.terminal.read(cx).contents());
        let Some(hot) = &mut program.hot else { return false };
        hot.noticed = changes;
        if let Some((at, before)) = hot.saved
            && (changes != before || at.elapsed() > NOTICING)
        {
            hot.saved = None;
            if changes == before {
                hot.is_behind = true;
                self.log(
                    OutputSource::HotReload,
                    "Recarga Dinâmica: a alteração chegou antes da hora.",
                    cx,
                );
                self.show_hot_notice(Some(HotReloadNotice::Missed), cx);
                return true;
            }
        }
        let Some(outcome) = outcome else { return true };
        if hot.seen == changes {
            return true;
        }
        hot.seen = changes;
        hot.needs_restart = matches!(outcome, Outcome::NeedsRestart(_));
        let (note, notice) = match outcome {
            Outcome::Unchanged => (None, None),
            Outcome::Broken(problems) => {
                self.log(OutputSource::HotReload, "Recarga Dinâmica: o código não compila.", cx);
                self.show_change_problems(problems, window, cx);
                (Some("Recarga Dinâmica: há erros no código"), None)
            }
            Outcome::NeedsRestart(problems) => {
                self.log(
                    OutputSource::HotReload,
                    "Recarga Dinâmica: esta alteração exige reiniciar o programa.",
                    cx,
                );
                self.show_change_problems(problems, window, cx);
                (Some("Recarga Dinâmica: reinício necessário"), Some(HotReloadNotice::NeedsRestart))
            }
        };
        if let (Some(note), Some(editor)) = (note, self.editor().cloned()) {
            editor.update(cx, |editor, cx| editor.set_note(note, cx));
        }
        self.show_hot_notice(notice, cx);
        true
    }

    /// A file was saved: `dotnet watch` should notice it.
    pub(super) fn expect_change(&mut self, path: &Path) {
        if path.extension().is_none_or(|extension| extension != "cs") {
            return;
        }
        for hot in self.run.programs.iter_mut().filter_map(|program| program.hot.as_mut()) {
            if hot.starting.project.parent().is_some_and(|folder| path.starts_with(folder)) {
                hot.saved = Some((Instant::now(), hot.noticed));
            }
        }
    }

    fn show_change_problems(
        &mut self,
        problems: Vec<Problem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_errors = problems.iter().any(|problem| problem.severity == Severity::Error);
        self.run.problems = problems;
        self.run.edited.clear();
        self.update_problems(cx);
        if let Some(editor) = self.editor().cloned().filter(|_| has_errors) {
            editor.update(cx, |editor, cx| editor.show_problems(window, cx));
        }
    }

    fn show_hot_notice(&self, notice: Option<HotReloadNotice>, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor() {
            editor.clone().update(cx, |editor, cx| editor.set_hot_notice(notice, cx));
        }
    }

    pub(super) fn on_changed(&mut self, changed: &Changed, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        self.log(
            OutputSource::HotReload,
            format!("Recarga Dinâmica: {}", changed.files.join(", ")),
            cx,
        );
        let note = match &changed.error {
            Some(error) => {
                self.log(
                    OutputSource::HotReload,
                    format!("Não foi possível aplicar a alteração: {error}"),
                    cx,
                );
                "Recarga Dinâmica não aplicada"
            }
            None => {
                let time = changed.milliseconds;
                self.log(
                    OutputSource::HotReload,
                    format!("Recarga Dinâmica aplicada em {time} ms"),
                    cx,
                );
                // What the last build or change complained about is solved.
                self.run.problems.clear();
                self.update_problems(cx);
                "Recarga Dinâmica aplicada"
            }
        };
        let is_partial = changed.is_stopped && changed.error.is_none();
        let notice = is_partial.then_some(HotReloadNotice::NextCall);
        editor.update(cx, |editor, cx| {
            editor.set_note(note, cx);
            editor.set_hot_notice(notice, cx);
        });
    }

    /// `Alt+F10`: applies what was edited, or starts the program with "Recarga Dinâmica".
    pub(super) fn hot_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(debugger) = self.debugger(cx) else { return };
        let mut hot = self.run.programs.iter().filter_map(|program| program.hot.as_ref());
        if hot.any(|hot| hot.needs_restart || hot.is_behind) {
            return self.restart_hot_reload(cx);
        }
        if debugger.read(cx).is_hot() {
            let dirty = self.dirty(cx);
            self.save_all(dirty, window, cx);
            return debugger.update(cx, |debugger, cx| debugger.apply_changes(cx));
        }
        if debugger.read(cx).is_active() {
            let message = "Este programa começou sem a Recarga Dinâmica. Pare e use Alt+F10.";
            return notify_error(message, window, cx);
        }
        let is_outside = self.editor().is_some_and(|editor| editor.read(cx).run_choice().outside);
        if is_outside {
            // There, `dotnet watch` applies the changes by itself, without the debugger.
            return self.start_program(true, window, cx);
        }
        debugger.update(cx, |debugger, _| debugger.clear_destination());
        self.start_debugging(true, window, cx);
    }

    /// "Reiniciar", after a change that a running program cannot receive.
    pub(super) fn restart_hot_reload(&mut self, cx: &mut Context<Self>) {
        let mut ending = Vec::new();
        for program in &mut self.run.programs {
            let Some(hot) = program.hot.as_mut() else { continue };
            // The answer to the question of `dotnet watch`, or the request, when it asked nothing.
            let keys = match (hot.needs_restart, hot.is_behind) {
                (true, _) => "y",
                (false, true) => RESTART,
                (false, false) => continue,
            };
            (hot.needs_restart, hot.is_behind, hot.saved) = (false, false, None);
            hot.is_restarting = true;
            program.terminal.read(cx).send(keys);
            ending.extend(program.session);
        }
        self.show_hot_notice(None, cx);
        self.run.problems.clear();
        self.update_problems(cx);
        let Some(debugger) = self.debugger(cx) else { return };
        cx.spawn(async move |_, cx| {
            // `dotnet watch` ends the program, but one that is stopped does not hear the request.
            // Ending it before that would look like the program ended by itself.
            cx.background_executor().timer(ENDING).await;
            debugger.update(cx, |debugger, cx| {
                ending.into_iter().for_each(|session| debugger.stop_session(session, cx));
            });
        })
        .detach();
    }

    pub(super) fn is_restarting(&self) -> bool {
        let mut hot = self.run.programs.iter().filter_map(|program| program.hot.as_ref());
        hot.any(HotReload::is_restarting)
    }
}
