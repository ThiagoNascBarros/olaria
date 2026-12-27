//! Build, run, packages and terminals.

use crate::views::editor::OutputSource;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::PathBuf,
    time::{Duration, Instant},
};

use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription, Task, Window};
use olaria_core::{
    config::session::RunChoice,
    debug::dap::Launch,
    dotnet::{
        DotnetError,
        build_summary::BuildSummary,
        commands::{binlog_path, build_args},
        configs::BuildStep,
        msbuild::{self, parse_diagnostic},
        solution::SolutionKind,
        testing,
    },
    http,
    language::problem::{Problem, Severity},
    support::process::Cancel,
    terminal::{ExternalProgram, ExternalState},
};

use super::{Workspace, hot_reload::HotReload, notify_error};
use crate::integrations::debugger::SessionId;
use crate::views::editor::{
    DocumentPanel, EditorView, RunOptions, TerminalCommand, TerminalEvent, TerminalPanel,
};

pub(super) use olaria_core::dotnet::commands::BuildKind;

/// Build in progress, result of the last one and program running.
#[derive(Default)]
pub(super) struct RunState {
    pub building: Option<Building>,
    /// The build and what comes after it. Dropping gives up on what has not happened yet.
    pub task: Option<Task<()>>,
    /// Test run up to reading the results, which not even Stop should drop.
    pub testing: Option<Task<()>>,
    /// Search for tests in progress.
    pub discovering: Option<Task<()>>,
    /// Whether the running tests are waiting for the debugger.
    pub awaits_debugger: bool,
    /// HTTP request in progress.
    pub sending: Option<Task<()>>,
    /// Where the lines of the run in progress go.
    pub source: OutputSource,
    /// Commands of the last run that succeeded, failed and were not started.
    pub counts: (usize, usize, usize),
    /// Error lines already seen, since MSBuild repeats them all in the final summary.
    pub seen: HashSet<String>,
    pub problems: Vec<Problem>,
    /// Files edited since that build.
    pub edited: HashSet<PathBuf>,
    pub programs: Vec<Program>,
    /// Programs in system terminal windows.
    pub outside: Vec<Outside>,
    /// Numbers the windows.
    pub next_outside: usize,
    /// Containers this run started, removed when it stops.
    pub containers: Vec<String>,
    /// Whether the debugged program has stopped at least once.
    pub has_stopped: bool,
    pub _debugger: Option<Subscription>,
}

/// A program in a tab.
pub(super) struct Program {
    pub terminal: Entity<TerminalPanel>,
    pub session: Option<SessionId>,
    /// The process, when the debugger let go of it: nothing else would end it.
    pub detached: Option<i64>,
    /// What makes the changes reach it, when it started with "Recarga Dinâmica".
    pub hot: Option<HotReload>,
}

/// A program in the system terminal. Dropping it terminates it.
pub(super) struct Outside {
    id: usize,
    program: ExternalProgram,
    /// What to debug when the window opens.
    launch: Option<(SharedString, Launch)>,
    pub session: Option<SessionId>,
    pub detached: Option<i64>,
    _polling: Task<()>,
}

/// A project to start.
#[derive(Debug, Clone)]
pub(super) struct Starting {
    pub project: PathBuf,
    pub profile: Option<String>,
    pub debugs: bool,
}

impl Starting {
    pub fn name(&self) -> SharedString {
        self.project.file_stem().unwrap_or_default().to_string_lossy().into_owned().into()
    }
}

impl Outside {
    pub fn finish(self, message: &str) {
        // Without the message, the window just closes.
        self.program.finish(message).ok();
    }
}

/// Interval between polls of the window, and how long to wait for it to open.
const POLL: Duration = Duration::from_millis(100);
const OPEN_ATTEMPTS: usize = 150;

/// A call to `dotnet`.
pub(super) struct DotnetCommand {
    pub arguments: Vec<OsString>,
    pub folder: PathBuf,
}

/// Build in progress. Dropping it interrupts `dotnet`.
pub(super) struct Building(Cancel);

impl Building {
    pub fn new(cancel: Cancel) -> Self {
        Self(cancel)
    }

    pub fn cancel(&self) {
        self.0.cancel();
    }
}

impl Drop for Building {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl Workspace {
    /// Finds what can be run in the solution and picks a default.
    pub(super) fn load_run_options(
        &mut self,
        editor: &Entity<EditorView>,
        choice: RunChoice,
        cx: &mut Context<Self>,
    ) {
        let solution = editor.read(cx).solution().clone();
        let editor = editor.downgrade();
        let loading = cx.background_spawn(async move {
            let projects = msbuild::startup_projects(&solution);
            let profiles: HashMap<_, _> = projects
                .iter()
                .map(|project| (project.file.clone(), msbuild::launch_profiles(project)))
                .collect();
            RunOptions { projects, profiles }
        });
        cx.spawn(async move |_, cx| {
            let options = loading.await;
            editor.update(cx, |editor, cx| editor.set_run_options(options, choice, cx)).ok();
        })
        .detach();
    }

    /// Saves everything and builds. Returns `false` if it did not succeed.
    pub(super) fn build(
        &mut self,
        kind: BuildKind,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<bool>> {
        self.build_all(kind, &[target], window, cx)
    }

    /// Builds one target after the other.
    pub(super) fn build_all(
        &mut self,
        kind: BuildKind,
        targets: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<bool>> {
        let options = self.settings.build;
        let root = self.editor().map(|editor| editor.read(cx).solution().root.clone());
        let stamp = jiff::Zoned::now().strftime("%Y%m%d-%H%M%S").to_string();
        let mut commands = Vec::new();
        let mut logs = Vec::new();
        for target in targets {
            let folder = target.parent().unwrap_or(target);
            for step in self.build_steps(target, cx) {
                let log = root
                    .as_deref()
                    .filter(|_| options.binlog)
                    .map(|root| binlog_path(root, &step.target, &stamp));
                commands.push(DotnetCommand {
                    arguments: build_args(kind, &step, options.verbosity, log.as_deref()),
                    folder: folder.to_path_buf(),
                });
                logs.extend(log);
            }
        }
        if commands.is_empty() {
            let message = "Nenhum projeto marcado para compilar nesta configuração.";
            notify_error(message, window, cx);
            return None;
        }
        let started = Instant::now();
        let building =
            self.execute("Compilando...", OutputSource::Build, commands, false, window, cx)?;
        Some(cx.spawn_in(window, async move |this, cx| {
            let result = building.await;
            let succeeded = result.is_ok();
            this.update_in(cx, |this, window, cx| {
                if matches!(result, Err(DotnetError::Cancelled)) {
                    this.log(OutputSource::Build, "Compilação cancelada.", cx);
                }
                let (succeeded, failed, skipped) = this.run.counts;
                let summary =
                    BuildSummary { kind, succeeded, failed, skipped, elapsed: started.elapsed() };
                for log in &logs {
                    let shown = log.display();
                    this.log(OutputSource::Build, format!("Log binário gravado em {shown}"), cx);
                }
                let now = jiff::Zoned::now().strftime("%H:%M").to_string();
                this.log(OutputSource::Build, summary.counts_line(), cx);
                this.log(OutputSource::Build, summary.time_line(&now), cx);
                match result {
                    Ok(()) | Err(DotnetError::Cancelled) => {}
                    Err(error) => this.report_build_failure(&error, window, cx),
                }
            })
            .ok();
            succeeded
        }))
    }

    /// Shows why `dotnet` failed: in the error list, if the errors are there, or in a notice.
    pub(super) fn report_build_failure(
        &mut self,
        error: &DotnetError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_listed = self.run.problems.iter().any(|p| p.severity == Severity::Error);
        match self.editor().cloned() {
            Some(editor) if is_listed && matches!(error, DotnetError::Failed { .. }) => {
                editor.update(cx, |editor, cx| editor.show_problems(window, cx));
            }
            _ => notify_error(error.to_string(), window, cx),
        }
    }

    /// Saves everything and runs the commands in sequence, with output and errors in the panels.
    ///
    /// A failing command does not stop the following ones, but its error is the one returned.
    /// `None` if another run is in progress.
    pub(super) fn execute(
        &mut self,
        busy: &'static str,
        source: OutputSource,
        commands: Vec<DotnetCommand>,
        debug: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<(), DotnetError>>> {
        if self.run.building.is_some() {
            return None;
        }
        let editor = self.editor()?.clone();
        let cancel = Cancel::default();
        self.run.building = Some(Building(cancel.clone()));
        self.run.awaits_debugger = debug;
        self.run.problems.clear();
        self.run.edited.clear();
        self.run.seen.clear();
        self.run.source = source;
        self.run.counts = (0, 0, commands.len());
        editor.update(cx, |editor, cx| {
            editor.output().update(cx, |output, cx| {
                output.clear_source(source, cx);
                output.show(source, cx);
            });
            editor.show_output(window, cx);
            editor.set_busy(Some(busy), cx);
        });
        self.update_problems(cx);

        let mut dotnet = self.dotnet.clone();
        if debug {
            // The test process announces its id and waits for the debugger.
            dotnet = dotnet.with_variable("VSTEST_HOST_DEBUG", "1");
        }
        let dirty = self.dirty(cx);
        Some(cx.spawn_in(window, async move |this, cx| {
            for panel in dirty {
                if !Self::save_document(&this, &panel, cx).await {
                    this.update(cx, |this, cx| this.finish_build(cx)).ok();
                    return Err(DotnetError::Cancelled);
                }
            }
            let (sender, lines) = async_channel::unbounded();
            let (finished, outcome) = async_channel::bounded(1);
            // A thread of its own: this can take minutes, and background threads are few.
            std::thread::spawn(move || {
                let mut result = Ok(());
                let mut counts = (0, 0, commands.len());
                for DotnetCommand { arguments, folder } in commands {
                    let ended = dotnet.run_until(&arguments, &folder, &cancel, &|line| {
                        sender.try_send(line).ok();
                    });
                    let is_cancelled = matches!(ended, Err(DotnetError::Cancelled));
                    counts.2 -= 1;
                    match &ended {
                        Ok(()) => counts.0 += 1,
                        // A cancelled one did not finish, as the ones after it.
                        Err(DotnetError::Cancelled) => counts.2 += 1,
                        Err(_) => counts.1 += 1,
                    }
                    if is_cancelled || result.is_ok() {
                        result = ended;
                    }
                    if is_cancelled {
                        break;
                    }
                }
                finished.try_send((result, counts)).ok();
            });
            while let Ok(line) = lines.recv().await {
                let mut batch = vec![line];
                while let Ok(line) = lines.try_recv() {
                    batch.push(line);
                }
                this.update_in(cx, |this, window, cx| this.on_build_lines(batch, window, cx)).ok();
            }
            let (result, counts) =
                outcome.recv().await.unwrap_or((Err(DotnetError::Cancelled), (0, 0, 0)));
            this.update(cx, |this, cx| {
                this.run.counts = counts;
                this.finish_build(cx);
            })
            .ok();
            result
        }))
    }

    fn on_build_lines(&mut self, lines: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.run.problems.len();
        for line in lines {
            if self.run.awaits_debugger
                && let Some(process) = testing::debug_host(&line)
            {
                self.attach_to_tests(process, window, cx);
            }
            if let Some(problem) = parse_diagnostic(&line)
                && self.run.seen.insert(line.trim().to_owned())
            {
                self.run.problems.push(problem);
            }
            self.log(self.run.source, line, cx);
        }
        if self.run.problems.len() != before {
            self.update_problems(cx);
        }
    }

    pub(super) fn finish_build(&mut self, cx: &mut Context<Self>) {
        self.run.building = None;
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| editor.set_busy(None, cx));
        }
        self.update_problems(cx);
    }

    pub(super) fn build_solution(
        &mut self,
        kind: BuildKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor() else { return };
        let editor = editor.read(cx);
        let target = match editor.solution().kind {
            SolutionKind::Folder => editor.run_choice().project.clone(),
            _ => Some(editor.solution().path.clone()),
        };
        let Some(target) = target else {
            return notify_error("Não há um projeto para compilar nesta pasta.", window, cx);
        };
        let then_test = kind != BuildKind::Clean && self.settings.tests.run_after_build;
        if let Some(building) = self.build(kind, target, window, cx) {
            self.run.task = Some(cx.spawn_in(window, async move |this, cx| {
                // "Executar testes após compilar", as in Visual Studio.
                if building.await && then_test {
                    this.update_in(cx, |this, window, cx| this.run_all_tests(window, cx)).ok();
                }
            }));
        }
    }

    /// Builds the chosen projects and runs them in terminals.
    ///
    /// With `watch`, `dotnet` watches the files and applies each saved change without restarting.
    pub(super) fn start_program(
        &mut self,
        watch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(starting) = self.startup_choice(window, cx) else { return };
        if self.run.building.is_some() {
            return;
        }
        if let Some(item) = Self::container_item(&starting) {
            return self.start_in_container(item, false, window, cx);
        }
        self.stop_program(cx);
        let projects: Vec<_> = starting.iter().map(|item| item.project.clone()).collect();
        let Some(building) = self.build_all(BuildKind::Build, &projects, window, cx) else {
            return;
        };
        self.run.task = Some(cx.spawn_in(window, async move |this, cx| {
            if !building.await {
                return;
            }
            this.update_in(cx, |this, window, cx| {
                for item in &starting {
                    this.run_without_debugging(item, watch, window, cx);
                }
            })
            .ok();
        }));
    }

    /// Runs a project already built, with `dotnet run`.
    pub(super) fn run_without_debugging(
        &mut self,
        starting: &Starting,
        watch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = self.dotnet_run(starting, watch, cx);
        let is_outside = self.editor().is_some_and(|editor| editor.read(cx).run_choice().outside);
        if is_outside {
            self.open_outside(&command, None, window, cx);
        } else if let Some(terminal) = self.open_terminal(command, window, cx) {
            self.run.programs.push(Program { terminal, session: None, detached: None, hot: None });
        }
        self.update_running(cx);
    }

    /// The command that runs a project already built. With `watch`, saving a file changes it.
    pub(super) fn dotnet_run(&self, starting: &Starting, watch: bool, cx: &App) -> TerminalCommand {
        let project = &starting.project;
        let step = BuildStep::project(project, &self.project_config(project, cx));
        let configuration = step.configuration.as_str();
        let file = project.to_string_lossy().into_owned();
        let mut arguments: Vec<String> = match watch {
            true => ["watch", "--project", &file, "run", "-c", configuration].to_vec(),
            false => ["run", "--no-build", "-c", configuration, "--project", &file].to_vec(),
        }
        .into_iter()
        .map(String::from)
        .collect();
        if let Some(platform) = &step.platform {
            arguments.push(format!("-p:Platform={platform}"));
        }
        match &starting.profile {
            Some(profile) => arguments.extend(["--launch-profile".into(), profile.clone()]),
            None => arguments.push("--no-launch-profile".into()),
        }
        TerminalCommand {
            title: starting.name(),
            folder: project.parent().unwrap_or(project).to_path_buf(),
            program: Some((self.dotnet.program().to_string_lossy().into(), arguments)),
            environment: HashMap::from([
                ("DOTNET_NOLOGO".into(), "1".into()),
                // A change that cannot be applied restarts without asking.
                ("DOTNET_WATCH_RESTART_ON_RUDE_EDIT".into(), "1".into()),
            ]),
        }
    }

    /// Interrupts the build or the running program.
    pub(super) fn stop_program(&mut self, cx: &mut Context<Self>) {
        match &self.run.building {
            // The task still needs to report that the build was interrupted.
            Some(Building(cancel)) => cancel.cancel(),
            None => self.run.task = None,
        }
        self.stop_running(cx);
    }

    /// Stops the program and the debugging session, without touching a build in progress.
    pub(super) fn stop_running(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor() {
            let debugger = editor.read(cx).debugger().clone();
            debugger.update(cx, |debugger, cx| debugger.stop(cx));
        }
        for program in std::mem::take(&mut self.run.programs) {
            end_process(program.detached);
            program.terminal.update(cx, |terminal, cx| terminal.stop(cx));
        }
        for outside in std::mem::take(&mut self.run.outside) {
            end_process(outside.detached);
        }
        self.remove_containers(cx);
        self.update_running(cx);
    }

    /// Ends the debugging of one of several programs.
    fn stop_session(&mut self, session: Option<SessionId>, cx: &mut Context<Self>) {
        if let (Some(session), Some(editor)) = (session, self.editor()) {
            let debugger = editor.read(cx).debugger().clone();
            debugger.update(cx, |debugger, cx| debugger.stop_session(session, cx));
        }
    }

    pub(super) fn update_running(&mut self, cx: &mut Context<Self>) {
        let outside = !self.run.outside.is_empty();
        let inside = self.run.programs.iter().any(|program| program.terminal.read(cx).is_running());
        if let Some(editor) = self.editor().cloned() {
            let is_debugging = editor.read(cx).debugger().read(cx).is_active();
            let running = inside || outside || is_debugging;
            editor.update(cx, |editor, cx| editor.set_running(running, outside, cx));
        }
    }

    /// Opens the program in the system terminal. With `launch`, the debugger starts it once the
    /// window is ready.
    pub(super) fn open_outside(
        &mut self,
        command: &TerminalCommand,
        launch: Option<(SharedString, Launch)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(terminal) = &self.system_terminal else {
            let message = "Nenhum terminal do sistema foi encontrado. Escolha \"Terminal da \
                           Olaria\" em Depurar > Executar em.";
            notify_error(message, window, cx);
            return;
        };
        let TerminalCommand { title, folder, program, environment } = command;
        let program = match terminal.open(title, folder, program.as_ref(), environment) {
            Ok(program) => program,
            Err(error) => {
                let message = format!("Não foi possível abrir o terminal do sistema: {error}");
                notify_error(message, window, cx);
                return;
            }
        };
        self.run.next_outside += 1;
        let id = self.run.next_outside;
        let polling = cx.spawn_in(window, async move |this, cx| {
            for attempt in 0.. {
                cx.background_executor().timer(POLL).await;
                let goes_on = this
                    .update_in(cx, |this, window, cx| this.poll_outside(id, attempt, window, cx))
                    .unwrap_or(false);
                if !goes_on {
                    return;
                }
            }
        });
        self.run.outside.push(Outside {
            id,
            program,
            launch,
            session: None,
            detached: None,
            _polling: polling,
        });
    }

    /// Watches the window. Returns `false` when there is nothing left to watch.
    fn poll_outside(
        &mut self,
        id: usize,
        attempt: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(at) = self.run.outside.iter().position(|outside| outside.id == id) else {
            return false;
        };
        let outside = &mut self.run.outside[at];
        match outside.program.poll() {
            ExternalState::Starting if attempt < OPEN_ATTEMPTS => return true,
            ExternalState::Starting => {
                notify_error("O terminal do sistema não abriu a tempo.", window, cx);
            }
            ExternalState::Running(device) => {
                if let Some((name, launch)) = outside.launch.take() {
                    if let Some(editor) = self.editor().cloned() {
                        editor.update(cx, |editor, cx| editor.set_debugging(true, window, cx));
                    }
                    let launch = Launch { terminal: device, ..launch };
                    let session = self.start_debugger(name, &launch, window, cx);
                    let mut open = self.run.outside.iter_mut();
                    if let Some(outside) = open.find(|outside| outside.id == id) {
                        outside.session = session;
                    }
                }
                return true;
            }
            ExternalState::Exited(_) | ExternalState::Closed => {}
        }
        let closed = self.run.outside.remove(at);
        end_process(closed.detached);
        self.stop_session(closed.session, cx);
        self.update_running(cx);
        false
    }

    /// Sends the request on a line of a `.http` file, as shown on screen.
    pub(super) fn send_request(
        &mut self,
        panel: &Entity<DocumentPanel>,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        if !panel.read(cx).is_http() {
            return;
        }
        let file = http::parse(&panel.read(cx).text(cx));
        let Some(request) = file.at(line) else {
            return notify_error("Não há uma requisição neste arquivo.", window, cx);
        };
        let resolved = file.resolve(request);
        let response = editor.update(cx, |editor, cx| editor.show_response(window, cx));
        let request = match resolved {
            Ok(request) => request,
            Err(error) => {
                let error = Err(error.to_string());
                return response.update(cx, |response, cx| response.finish(error, window, cx));
            }
        };
        let title = format!("Enviando {} {}", request.method, request.url);
        response.update(cx, |response, cx| response.start(title, cx));
        let (sender, received) = async_channel::bounded(1);
        // A thread of its own: a slow server would tie up one of the few background threads.
        std::thread::spawn(move || {
            sender.try_send(http::send(&request).map_err(|error| error.to_string())).ok();
        });
        // Replacing the task drops the response to the previous request.
        self.run.sending = Some(cx.spawn_in(window, async move |_, cx| {
            let Ok(result) = received.recv().await else { return };
            response.update_in(cx, |response, window, cx| response.finish(result, window, cx)).ok();
        }));
    }

    pub(super) fn send_request_at_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.editor().and_then(|editor| editor.read(cx).active().cloned());
        if let Some(active) = active {
            let line = active.read(cx).cursor(cx).0.saturating_sub(1);
            self.send_request(&active, usize::try_from(line).unwrap_or_default(), window, cx);
        }
    }

    pub(super) fn open_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let folder = editor.read(cx).solution().root.clone();
        let command = TerminalCommand { title: "Terminal".into(), folder, ..Default::default() };
        self.open_terminal(command, window, cx);
    }

    pub(super) fn open_terminal(
        &mut self,
        command: TerminalCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TerminalPanel>> {
        let editor = self.editor()?.clone();
        Some(editor.update(cx, |editor, cx| editor.add_terminal(command, window, cx)))
    }

    pub(super) fn on_terminal_event(
        &mut self,
        panel: &Entity<TerminalPanel>,
        event: &TerminalEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.run.programs.iter().position(|program| program.terminal == *panel);
        if let Some(at) = at.filter(|_| *event == TerminalEvent::Exited) {
            let closed = self.run.programs.remove(at);
            end_process(closed.detached);
            self.stop_session(closed.session, cx);
        }
        if *event == TerminalEvent::CloseRequested {
            panel.update(cx, |panel, cx| panel.stop(cx));
            if let Some(editor) = self.editor().cloned() {
                editor.update(cx, |editor, cx| editor.remove_terminal(panel, window, cx));
            }
        }
        self.update_running(cx);
    }

    pub(super) fn show_packages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let dotnet = self.dotnet.clone();
        editor.update(cx, |editor, cx| editor.show_packages(dotnet, None, window, cx));
    }

    /// Paths in the recent list, from the disk, for tests.
    pub fn recent_paths(&self) -> Vec<PathBuf> {
        let entries = self.recents.list().unwrap_or_default();
        entries.into_iter().map(|entry| entry.path).collect()
    }

    /// Text of the open terminals, for tests.
    pub fn terminal_text(&self, cx: &App) -> String {
        let Some(editor) = self.editor() else { return String::new() };
        let terminals = editor.read(cx).terminals();
        terminals.map(|panel| panel.read(cx).contents()).collect::<Vec<_>>().join("\n")
    }

    /// Text of the "Saída" panel, for tests.
    pub fn output_text(&self, cx: &App) -> String {
        self.editor().map(|editor| editor.read(cx).output().read(cx).text()).unwrap_or_default()
    }

    /// Whether a build, restore or test run is in progress, for tests.
    pub fn is_building(&self) -> bool {
        self.run.building.is_some()
    }
}

/// Ends a program that the debugger let go of.
fn end_process(process: Option<i64>) {
    if let Some(process) = process {
        olaria_core::support::processes::end(process);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_the_solution_interrupts_its_build() {
        let cancel = Cancel::default();
        let state = RunState { building: Some(Building(cancel.clone())), ..RunState::default() };
        assert!(!cancel.is_cancelled());
        drop(state);
        assert!(cancel.is_cancelled());
    }
}
