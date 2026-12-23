//! Debug: start with the debugger, step through and breakpoints.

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
    integrations::debugger::{Debugger, DebuggerEvent, expression_at_cursor},
    views::editor::{DebugPanelKind, TerminalCommand},
};

impl Workspace {
    fn debugger(&self, cx: &gpui_kit::App) -> Option<Entity<Debugger>> {
        Some(self.editor()?.read(cx).debugger().clone())
    }

    /// Continues the paused program, or builds and starts a new one with the debugger.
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
            let Ok(config) = this.read_with(cx, |this, cx| this.project_config(&project, cx))
            else {
                return;
            };
            let preparing = cx.background_spawn({
                let (choice, project) = (choice.clone(), project.clone());
                async move {
                    let profile =
                        choice.profile.map(|name| msbuild::launch_profile(&project, &name));
                    let target = msbuild::target_path(&dotnet, &project, &config);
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

    /// Downloads the debugger the first time. Returns `false`, with a notice, if it failed.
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
        // Another program may have been started while this one was being prepared.
        self.stop_running(cx);
        let Some(editor) = self.editor().cloned() else { return };
        let folder = project.parent().unwrap_or(project).to_path_buf();
        let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        // Whoever holds the terminal just waits: the program is started by the debugger and uses this
        // terminal. Ctrl+C ends the waiting process, and with it the debugging session.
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
            // The terminal comes last so it is in front: the program may ask for input there.
            editor.set_debugging(true, window, cx);
            editor.add_terminal(command, window, cx)
        });
        let Some(device) = terminal.read(cx).device().map(Into::into) else {
            // The terminal itself shows why it did not open.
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

    /// Project and options chosen in the toolbar. Warns if there is nothing to start.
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
                // After the first stop, the panel the user chose applies.
                if !std::mem::replace(&mut self.run.has_stopped, true) {
                    editor.update(cx, |editor, cx| {
                        editor.show_debug_panel(DebugPanelKind::Locals, window, cx);
                    });
                }
                window.activate_window();
            }
            DebuggerEvent::Visualize(title, visual) => {
                editor.update(cx, |editor, cx| {
                    editor.show_visualizer(title.clone(), visual.clone(), window, cx);
                });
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

    /// File and line of the cursor, 0-based.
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

    /// "Inspeção Rápida": the expression at the cursor goes to "Inspeção".
    pub(super) fn quick_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let active = editor.read(cx).active().cloned();
        let Some(expression) = active.and_then(|active| expression_at_cursor(active.read(cx), cx))
        else {
            return;
        };
        editor.update(cx, |editor, cx| {
            let debugger = editor.debugger().clone();
            debugger.update(cx, |debugger, cx| debugger.add_watch(expression, cx));
            editor.show_debug_panel(DebugPanelKind::Watch, window, cx);
        });
    }

    /// "Exportar CSV" of a visualizer: asks where and writes it.
    pub(super) fn export_csv(
        &mut self,
        name: &str,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor() else { return };
        let picking = cx.prompt_for_new_path(&editor.read(cx).solution().root, Some(name));
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(path))) = picking.await else { return };
            let writing = cx.background_spawn(async move { write_text(&path, &text) });
            if let Err(error) = writing.await {
                let message = format!("Não foi possível exportar: {error}");
                cx.update(|window, cx| notify_error(message, window, cx)).ok();
            }
        })
        .detach();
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

fn write_text(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)
}
