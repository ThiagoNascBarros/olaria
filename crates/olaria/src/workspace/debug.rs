//! Depurar: iniciar com o depurador, passo a passo e pontos de interrupção.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use gpui_kit::{AppContext as _, AsyncWindowContext, Context, Entity, WeakEntity, Window};
use olaria_core::{
    config::session::RunChoice,
    debug::dap::Launch,
    dotnet::msbuild::{self, LaunchProfile},
};

use super::{Workspace, notify_error, run::BuildKind};
use crate::{
    dialogs::ask_text,
    integrations::debugger::{Debugger, DebuggerEvent},
    views::editor::{DebugPanelKind, TerminalCommand},
};

impl Workspace {
    fn debugger(&self, cx: &gpui_kit::App) -> Option<Entity<Debugger>> {
        Some(self.editor()?.read(cx).debugger().clone())
    }

    /// Continua o programa parado, ou compila e inicia um novo com o depurador.
    pub(super) fn debug(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(debugger) = self.debugger(cx) else { return };
        if debugger.read(cx).is_active() {
            return debugger.update(cx, |debugger, cx| debugger.resume("continue", cx));
        }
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
            if !Self::ensure_debugger(&this, &debugger, cx).await {
                return;
            }
            let Ok(dotnet) = this.read_with(cx, |this, _| this.dotnet.clone()) else { return };
            let preparing = cx.background_spawn({
                let (choice, project) = (choice.clone(), project.clone());
                async move {
                    let profile =
                        choice.profile.map(|name| msbuild::launch_profile(&project, &name));
                    let target = msbuild::target_path(&dotnet, &project, choice.release);
                    target.map(|target| (target, profile.unwrap_or_default()))
                }
            });
            let prepared = preparing.await;
            this.update_in(cx, |this, window, cx| match prepared {
                Ok((target, _)) if target.as_os_str().is_empty() => {
                    let message = "Escolha uma única versão do .NET no projeto para depurar.";
                    notify_error(message, window, cx);
                }
                Ok((target, profile)) => {
                    this.launch(&choice, &project, target, profile, window, cx);
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        }));
    }

    /// Baixa o depurador se for a primeira vez. Devolve `false`, com um aviso, se não deu.
    pub(super) async fn ensure_debugger(
        this: &WeakEntity<Self>,
        debugger: &Entity<Debugger>,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let tool = debugger.read_with(cx, |debugger, _| debugger.tool().clone());
        if tool.is_installed() {
            return true;
        }
        this.update(cx, |this, cx| this.log("Baixando o depurador (netcoredbg)...", cx)).ok();
        let Err(error) = cx.background_spawn(async move { tool.install() }).await else {
            return true;
        };
        let message = format!("Não foi possível baixar o depurador: {error}");
        cx.update(|window, cx| notify_error(message, window, cx)).ok();
        false
    }

    fn launch(
        &mut self,
        choice: &RunChoice,
        project: &Path,
        target: PathBuf,
        profile: LaunchProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Outro programa pode ter sido iniciado enquanto este era preparado.
        self.stop_running(cx);
        let Some(editor) = self.editor().cloned() else { return };
        let folder = project.parent().unwrap_or(project).to_path_buf();
        let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        // Quem ocupa o terminal só espera: o programa é iniciado pelo depurador e usa este
        // terminal. Ctrl+C encerra quem espera, e com isso a depuração.
        let command = TerminalCommand {
            title: name.into(),
            folder: folder.clone(),
            program: (!choice.outside).then(|| ("sleep".into(), vec!["infinity".into()])),
            environment: HashMap::new(),
        };
        let mut arguments = vec![target.into_os_string()];
        arguments.extend(profile.arguments.into_iter().map(Into::into));
        let launch = Launch {
            program: self.dotnet.program().into(),
            arguments,
            folder,
            environment: profile.environment,
            terminal: PathBuf::new(),
        };
        self.run.has_stopped = false;
        if choice.outside {
            self.open_outside(&command, Some(launch), window, cx);
            return self.update_running(cx);
        }
        let terminal = editor.update(cx, |editor, cx| {
            // O terminal vem por último para ficar à frente: o programa pode pedir algo nele.
            editor.set_debugging(true, window, cx);
            editor.add_terminal(command, window, cx)
        });
        let Some(device) = terminal.read(cx).device().map(Into::into) else {
            // O próprio terminal mostra por que não abriu.
            return editor.update(cx, |editor, cx| editor.set_debugging(false, window, cx));
        };
        self.run.program = Some(terminal);
        self.start_debugger(&Launch { terminal: device, ..launch }, window, cx);
        self.update_running(cx);
    }

    pub(super) fn start_debugger(
        &mut self,
        launch: &Launch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let debugger = editor.read(cx).debugger().clone();
        let started = debugger.update(cx, |debugger, cx| debugger.start(launch, cx));
        if let Err(error) = started {
            self.stop_program(cx);
            editor.update(cx, |editor, cx| editor.set_debugging(false, window, cx));
            notify_error(format!("Não foi possível iniciar o depurador: {error}"), window, cx);
        }
    }

    /// Projeto e opções escolhidos na barra. Avisa se não há o que iniciar.
    pub(super) fn startup_choice(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(RunChoice, PathBuf)> {
        let choice = self.editor()?.read(cx).run_choice().clone();
        let Some(project) = choice.project.clone() else {
            notify_error("Esta solução não tem um projeto executável.", window, cx);
            return None;
        };
        Some((choice, project))
    }

    pub(super) fn on_debugger_event(
        &mut self,
        _: &Entity<Debugger>,
        event: &DebuggerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        match event {
            DebuggerEvent::ShowCode(path, position) => {
                self.open_file(&editor, path.clone(), Some(*position), window, cx);
            }
            DebuggerEvent::Stopped => {
                // Depois da primeira parada, vale o painel que o usuário escolheu.
                if !std::mem::replace(&mut self.run.has_stopped, true) {
                    editor.update(cx, |editor, cx| {
                        editor.show_debug_panel(DebugPanelKind::Locals, window, cx);
                    });
                }
                window.activate_window();
            }
            DebuggerEvent::Log(line) => self.log(line.clone(), cx),
            DebuggerEvent::Ended(message) => {
                if let Some(program) = self.run.program.take() {
                    program.update(cx, |program, cx| program.finish(message.clone(), cx));
                }
                if let Some(outside) = self.run.outside.take() {
                    outside.finish(message);
                }
                editor.update(cx, |editor, cx| editor.set_debugging(false, window, cx));
                self.update_running(cx);
            }
        }
    }

    pub(super) fn step(&mut self, command: &'static str, cx: &mut Context<Self>) {
        if let Some(debugger) = self.debugger(cx) {
            debugger.update(cx, |debugger, cx| debugger.resume(command, cx));
        }
    }

    pub(super) fn pause(&mut self, cx: &mut Context<Self>) {
        if let Some(debugger) = self.debugger(cx) {
            debugger.update(cx, |debugger, cx| debugger.pause(cx));
        }
    }

    /// Arquivo e linha do cursor, a partir de 0.
    fn cursor_line(&self, cx: &gpui_kit::App) -> Option<(PathBuf, usize)> {
        let active = self.editor()?.read(cx).active()?.read(cx);
        let line = usize::try_from(active.cursor(cx).0).ok()?.checked_sub(1)?;
        Some((active.document().path().to_path_buf(), line))
    }

    pub(super) fn toggle_breakpoint(&mut self, cx: &mut Context<Self>) {
        let Some((path, line)) = self.cursor_line(cx) else { return };
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| editor.toggle_breakpoint(&path, line, cx));
        }
    }

    pub(super) fn edit_condition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some((path, line)), Some(debugger)) = (self.cursor_line(cx), self.debugger(cx)) else {
            return;
        };
        if path.extension().is_none_or(|extension| extension != "cs") {
            return;
        }
        let current = debugger.read(cx).condition(&path, line).unwrap_or_default().to_owned();
        cx.spawn_in(window, async move |_, cx| {
            let title = format!("Parar na linha {} quando", line + 1);
            if let Some(condition) = ask_text(title, "Aplicar", current, cx).await {
                debugger.update(cx, |debugger, cx| {
                    debugger.set_condition(&path, line, condition, cx);
                });
            }
        })
        .detach();
    }
}
