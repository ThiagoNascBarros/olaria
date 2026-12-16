//! Compilar, executar, pacotes e terminais.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::PathBuf,
    time::Duration,
};

use gpui_kit::{App, AppContext as _, Context, Entity, Subscription, Task, Window};
use olaria_core::{
    config::session::RunChoice,
    debug::dap::Launch,
    dotnet::{
        DotnetError,
        msbuild::{self, parse_diagnostic},
        solution::SolutionKind,
        testing,
    },
    http,
    language::problem::{Problem, Severity},
    support::process::Cancel,
    terminal::{ExternalProgram, ExternalState},
};

use super::{Workspace, notify_error};
use crate::views::editor::{
    DocumentPanel, EditorView, RunOptions, TerminalCommand, TerminalEvent, TerminalPanel,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BuildKind {
    Build,
    Rebuild,
    Clean,
}

/// Compilação em andamento, resultado da última e programa em execução.
#[derive(Default)]
pub(super) struct RunState {
    pub building: Option<Building>,
    /// Compilação e o que vem depois dela. Descartar desiste do que ainda não aconteceu.
    pub task: Option<Task<()>>,
    /// Execução dos testes até a leitura dos resultados, que nem o Parar deve descartar.
    pub testing: Option<Task<()>>,
    /// Procura por testes em andamento.
    pub discovering: Option<Task<()>>,
    /// Se os testes em execução esperam o depurador.
    pub awaits_debugger: bool,
    /// Requisição HTTP em andamento.
    pub sending: Option<Task<()>>,
    /// Linhas com erros já vistas, pois o MSBuild repete todas no resumo final.
    pub seen: HashSet<String>,
    pub problems: Vec<Problem>,
    pub program: Option<Entity<TerminalPanel>>,
    /// Programa em uma janela do terminal do sistema.
    pub outside: Option<Outside>,
    /// Se o programa depurado já parou alguma vez.
    pub has_stopped: bool,
    pub _debugger: Option<Subscription>,
}

/// Um programa no terminal do sistema. Descartar o encerra.
pub(super) struct Outside {
    program: ExternalProgram,
    /// O que depurar quando a janela abrir.
    launch: Option<Launch>,
    _polling: Task<()>,
}

impl Outside {
    pub fn finish(self, message: &str) {
        // Sem a mensagem, a janela só se fecha.
        self.program.finish(message).ok();
    }
}

/// Intervalo entre as consultas à janela, e quanto esperar que ela abra.
const POLL: Duration = Duration::from_millis(100);
const OPEN_ATTEMPTS: usize = 150;

/// Uma chamada ao `dotnet`.
pub(super) struct DotnetCommand {
    pub arguments: Vec<OsString>,
    pub folder: PathBuf,
}

/// Compilação em andamento. Descartar interrompe o `dotnet`.
pub(super) struct Building(Cancel);

impl Drop for Building {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl Workspace {
    /// Descobre o que pode ser executado na solução e escolhe um padrão.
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

    /// Salva tudo e compila. Devolve `false` se não deu certo.
    pub(super) fn build(
        &mut self,
        kind: BuildKind,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<bool>> {
        let release = self.editor()?.read(cx).run_choice().release;
        let folder = target.parent().unwrap_or(&target).to_path_buf();
        let verb = if kind == BuildKind::Clean { "clean" } else { "build" };
        let mut arguments = vec![verb.into(), target.into_os_string()];
        let configuration = if release { "Release" } else { "Debug" };
        arguments.extend(["-c".into(), configuration.into(), "-nologo".into()]);
        // O formato clássico, uma linha por erro, é o que dá para interpretar.
        arguments.extend(["-v".into(), "minimal".into(), "-tl:off".into()]);
        if kind == BuildKind::Rebuild {
            arguments.push("--no-incremental".into());
        }
        let commands = vec![DotnetCommand { arguments, folder }];
        let building = self.execute("Compilando...", commands, false, window, cx)?;
        Some(cx.spawn_in(window, async move |this, cx| {
            let result = building.await;
            let succeeded = result.is_ok();
            this.update_in(cx, |this, window, cx| match result {
                Ok(()) => {}
                Err(DotnetError::Cancelled) => this.log("Compilação interrompida.", cx),
                Err(error) => this.report_build_failure(&error, window, cx),
            })
            .ok();
            succeeded
        }))
    }

    /// Mostra por que o `dotnet` falhou: na lista de erros, se eles estão lá, ou em um aviso.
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

    /// Salva tudo e roda os comandos em sequência, com a saída e os erros nos painéis.
    ///
    /// Um comando que falha não impede os seguintes, mas é o erro devolvido. `None` se outra
    /// execução está em andamento.
    pub(super) fn execute(
        &mut self,
        busy: &'static str,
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
        self.run.seen.clear();
        editor.update(cx, |editor, cx| {
            editor.output().update(cx, |output, cx| output.clear(cx));
            editor.show_output(window, cx);
            editor.set_busy(Some(busy), cx);
        });
        self.update_problems(cx);

        let mut dotnet = self.dotnet.clone();
        if debug {
            // O processo dos testes anuncia o número dele e espera o depurador.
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
            // Uma linha de execução própria: isto pode durar minutos, e as de fundo são poucas.
            std::thread::spawn(move || {
                let mut result = Ok(());
                for DotnetCommand { arguments, folder } in commands {
                    let ended = dotnet.run_until(&arguments, &folder, &cancel, &|line| {
                        sender.try_send(line).ok();
                    });
                    let is_cancelled = matches!(ended, Err(DotnetError::Cancelled));
                    if is_cancelled || result.is_ok() {
                        result = ended;
                    }
                    if is_cancelled {
                        break;
                    }
                }
                finished.try_send(result).ok();
            });
            while let Ok(line) = lines.recv().await {
                let mut batch = vec![line];
                while let Ok(line) = lines.try_recv() {
                    batch.push(line);
                }
                this.update_in(cx, |this, window, cx| this.on_build_lines(batch, window, cx)).ok();
            }
            let result = outcome.recv().await.unwrap_or(Err(DotnetError::Cancelled));
            this.update(cx, |this, cx| this.finish_build(cx)).ok();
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
            self.log(line, cx);
        }
        if self.run.problems.len() != before {
            self.update_problems(cx);
        }
    }

    fn finish_build(&mut self, cx: &mut Context<Self>) {
        self.run.building = None;
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| editor.set_busy(None, cx));
        }
        self.update_problems(cx);
    }

    /// Junta os erros ao vivo com os da última compilação. Para um arquivo que o servidor de C#
    /// está acompanhando, valem só os dele, que refletem o que foi digitado depois.
    pub(super) fn update_problems(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let mut problems = self.run.problems.clone();
        if let Some((language, _)) = &self.language {
            let language = language.read(cx);
            problems.retain(|problem| !language.covers(&problem.path));
            problems.extend(language.problems().cloned());
        }
        editor.read(cx).problems().clone().update(cx, |panel, cx| panel.set(problems, cx));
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
        if let Some(building) = self.build(kind, target, window, cx) {
            self.run.task = Some(cx.background_spawn(async move {
                building.await;
            }));
        }
    }

    /// Compila o projeto escolhido e o executa em um terminal.
    ///
    /// Com `watch`, o `dotnet` acompanha os arquivos e aplica cada alteração salva sem reiniciar.
    pub(super) fn start_program(
        &mut self,
        watch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((choice, project)) = self.startup_choice(window, cx) else { return };
        if self.run.building.is_some() {
            return;
        }
        self.stop_program(cx);
        let Some(building) = self.build(BuildKind::Build, project.clone(), window, cx) else {
            return;
        };
        self.run.task = Some(cx.spawn_in(window, async move |this, cx| {
            if !building.await {
                return;
            }
            this.update_in(cx, |this, window, cx| {
                let configuration = if choice.release { "Release" } else { "Debug" };
                let file = project.to_string_lossy().into_owned();
                let mut arguments: Vec<String> = match watch {
                    true => ["watch", "--project", &file, "run", "-c", configuration].to_vec(),
                    false => {
                        ["run", "--no-build", "-c", configuration, "--project", &file].to_vec()
                    }
                }
                .into_iter()
                .map(String::from)
                .collect();
                match choice.profile {
                    Some(profile) => arguments.extend(["--launch-profile".into(), profile]),
                    None => arguments.push("--no-launch-profile".into()),
                }
                let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let command = TerminalCommand {
                    title: name.into(),
                    folder: project.parent().unwrap_or(&project).to_path_buf(),
                    program: Some((this.dotnet.program().to_string_lossy().into(), arguments)),
                    environment: HashMap::from([
                        ("DOTNET_NOLOGO".into(), "1".into()),
                        // Uma alteração que não dá para aplicar reinicia sem perguntar.
                        ("DOTNET_WATCH_RESTART_ON_RUDE_EDIT".into(), "1".into()),
                    ]),
                };
                if choice.outside {
                    this.open_outside(&command, None, window, cx);
                } else {
                    this.run.program = this.open_terminal(command, window, cx);
                }
                this.update_running(cx);
            })
            .ok();
        }));
    }

    /// Interrompe a compilação ou o programa em execução.
    pub(super) fn stop_program(&mut self, cx: &mut Context<Self>) {
        match &self.run.building {
            // A tarefa ainda precisa contar que a compilação foi interrompida.
            Some(Building(cancel)) => cancel.cancel(),
            None => self.run.task = None,
        }
        self.stop_running(cx);
    }

    /// Encerra o programa e a depuração, sem mexer em uma compilação em andamento.
    pub(super) fn stop_running(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor() {
            let debugger = editor.read(cx).debugger().clone();
            debugger.update(cx, |debugger, cx| debugger.stop(cx));
        }
        if let Some(program) = self.run.program.take() {
            program.update(cx, |program, cx| program.stop(cx));
        }
        self.run.outside = None;
        self.update_running(cx);
    }

    pub(super) fn update_running(&mut self, cx: &mut Context<Self>) {
        let outside = self.run.outside.is_some();
        let inside = self.run.program.as_ref().is_some_and(|p| p.read(cx).is_running());
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| editor.set_running(inside || outside, outside, cx));
        }
    }

    /// Abre o programa no terminal do sistema. Com `launch`, quem o inicia é o depurador, quando a
    /// janela estiver pronta.
    pub(super) fn open_outside(
        &mut self,
        command: &TerminalCommand,
        launch: Option<Launch>,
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
        let polling = cx.spawn_in(window, async move |this, cx| {
            for attempt in 0.. {
                cx.background_executor().timer(POLL).await;
                let goes_on = this
                    .update_in(cx, |this, window, cx| this.poll_outside(attempt, window, cx))
                    .unwrap_or(false);
                if !goes_on {
                    return;
                }
            }
        });
        self.run.outside = Some(Outside { program, launch, _polling: polling });
    }

    /// Acompanha a janela. Devolve `false` quando não há mais o que acompanhar.
    fn poll_outside(
        &mut self,
        attempt: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(outside) = &mut self.run.outside else { return false };
        match outside.program.poll() {
            ExternalState::Starting if attempt < OPEN_ATTEMPTS => return true,
            ExternalState::Starting => {
                notify_error("O terminal do sistema não abriu a tempo.", window, cx);
            }
            ExternalState::Running(device) => {
                if let Some(launch) = outside.launch.take() {
                    if let Some(editor) = self.editor().cloned() {
                        editor.update(cx, |editor, cx| editor.set_debugging(true, window, cx));
                    }
                    self.start_debugger(&Launch { terminal: device, ..launch }, window, cx);
                }
                return true;
            }
            ExternalState::Exited(_) | ExternalState::Closed => {}
        }
        self.stop_running(cx);
        false
    }

    /// Envia a requisição da linha de um arquivo `.http`, como está na tela.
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
        // Uma linha de execução própria: um servidor lento prenderia uma das poucas de fundo.
        std::thread::spawn(move || {
            sender.try_send(http::send(&request).map_err(|error| error.to_string())).ok();
        });
        // Trocar a tarefa descarta a resposta da requisição anterior.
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

    fn open_terminal(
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
        if *event == TerminalEvent::Exited && self.run.program.as_ref() == Some(panel) {
            self.stop_running(cx);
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
        editor.update(cx, |editor, cx| editor.show_packages(dotnet, window, cx));
    }

    /// Texto dos terminais abertos, para os testes.
    pub fn terminal_text(&self, cx: &App) -> String {
        let Some(editor) = self.editor() else { return String::new() };
        let terminals = editor.read(cx).terminals();
        terminals.map(|panel| panel.read(cx).contents()).collect::<Vec<_>>().join("\n")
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
