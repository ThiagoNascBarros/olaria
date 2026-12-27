//! Debug: start with the debugger, step through and breakpoints.

use crate::views::editor::OutputSource;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Entity, SharedString, WeakEntity, Window,
};
use olaria_core::{
    debug::dap::Launch,
    dotnet::msbuild::{self, LaunchProfile},
};

use super::{
    Workspace,
    hot_reload::HotReload,
    notify_error,
    run::{BuildKind, Program, Starting},
};
use crate::{
    integrations::debugger::{Debugger, DebuggerEvent, SessionId, expression_at_cursor},
    views::editor::{DebugPanelKind, TerminalCommand},
};

impl Workspace {
    pub(super) fn debugger(&self, cx: &gpui_kit::App) -> Option<Entity<Debugger>> {
        Some(self.editor()?.read(cx).debugger().clone())
    }

    /// Continues the paused program, or builds and starts a new one with the debugger.
    pub(super) fn debug(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(debugger) = self.debugger(cx) else { return };
        if debugger.read(cx).is_active() {
            return debugger.update(cx, |debugger, cx| debugger.resume("continue", cx));
        }
        let is_hot = debugger.read(cx).options().hot_reload;
        self.start_debugging(is_hot, window, cx);
    }

    /// Builds and starts with the debugger. With `hot`, saving changes the program.
    pub(super) fn start_debugging(
        &mut self,
        hot: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(debugger) = self.debugger(cx) else { return };
        let Some(starting) = self.startup_choice(window, cx) else { return };
        if self.run.building.is_some() {
            return;
        }
        if let Some(item) = Self::container_item(&starting) {
            return self.start_in_container(item, true, window, cx);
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
            let debugs = starting.iter().any(|item| item.debugs);
            if debugs && !Self::ensure_debugger(&this, &debugger, cx).await {
                return;
            }
            let is_hot = hot && Self::has_hot_reload(&this, &starting, cx).await;
            // Prepared before starting any, so they start together.
            let mut ready = Vec::new();
            for item in starting {
                if !item.debugs || is_hot {
                    ready.push((item, None));
                    continue;
                }
                let Ok((dotnet, config)) = this.read_with(cx, |this, cx| {
                    (this.dotnet.clone(), this.project_config(&item.project, cx))
                }) else {
                    return;
                };
                let preparing = cx.background_spawn({
                    let (profile, project) = (item.profile.clone(), item.project.clone());
                    async move {
                        let profile = profile.map(|name| msbuild::launch_profile(&project, &name));
                        let target = msbuild::target_path(&dotnet, &project, &config);
                        target.map(|target| (target, profile.unwrap_or_default()))
                    }
                });
                let error = match preparing.await {
                    Ok((target, _)) if target.as_os_str().is_empty() => {
                        "Escolha uma única versão do .NET no projeto para depurar.".to_owned()
                    }
                    Ok(prepared) => {
                        ready.push((item, Some(prepared)));
                        continue;
                    }
                    Err(error) => error.to_string(),
                };
                cx.update(|window, cx| notify_error(error, window, cx)).ok();
                return;
            }
            this.update_in(cx, |this, window, cx| {
                // Another program may have been started while these were being prepared.
                this.stop_running(cx);
                this.run.has_stopped = false;
                for (item, prepared) in ready {
                    match prepared {
                        Some((target, profile)) => this.launch(&item, target, profile, window, cx),
                        None if item.debugs => this.launch_hot(item, window, cx),
                        None => this.run_without_debugging(&item, false, window, cx),
                    }
                }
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
        this.update(cx, |this, cx| {
            this.log(OutputSource::Debug, "Baixando o depurador (netcoredbg)...", cx)
        })
        .ok();
        let Err(error) = cx.background_spawn(async move { tool.install() }).await else {
            return true;
        };
        let message = format!("Não foi possível baixar o depurador: {error}");
        cx.update(|window, cx| notify_error(message, window, cx)).ok();
        false
    }

    fn launch(
        &mut self,
        starting: &Starting,
        target: PathBuf,
        profile: LaunchProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let is_outside = editor.read(cx).run_choice().outside;
        let folder = starting.project.parent().unwrap_or(&starting.project).to_path_buf();
        let name = starting.name();
        // Whoever holds the terminal just waits: the program is started by the debugger and uses this
        // terminal. Ctrl+C ends the waiting process, and with it the debugging session.
        let command = TerminalCommand {
            title: name.clone(),
            folder: folder.clone(),
            program: (!is_outside).then(|| ("sleep".into(), vec!["infinity".into()])),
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
        if is_outside {
            self.open_outside(&command, Some((name, launch)), window, cx);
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
        let launch = Launch { terminal: device, ..launch };
        let session = self.start_debugger(name, &launch, window, cx);
        if session.is_some() {
            self.run.programs.push(Program { terminal, session, detached: None, hot: None });
        }
        self.update_running(cx);
    }

    pub(super) fn start_debugger(
        &mut self,
        name: SharedString,
        launch: &Launch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<SessionId> {
        let debugger = self.debugger(cx)?;
        let started = debugger.update(cx, |debugger, cx| debugger.start(name, launch, cx));
        self.check_started(started, window, cx)
    }

    /// Warns about a debugger that did not start.
    pub(super) fn check_started(
        &mut self,
        started: Result<SessionId, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<SessionId> {
        let error = match started {
            Ok(session) => return Some(session),
            Err(error) => error,
        };
        self.stop_program(cx);
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| editor.set_debugging(false, window, cx));
        }
        notify_error(format!("Não foi possível iniciar o depurador: {error}"), window, cx);
        None
    }

    /// Projects and options chosen in the toolbar. Warns if there is nothing to start.
    pub(super) fn startup_choice(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<Starting>> {
        let starting = self.editor()?.read(cx).starting();
        if starting.is_empty() {
            notify_error("Esta solução não tem um projeto executável.", window, cx);
            return None;
        }
        let item = |(project, profile, debugs)| Starting { project, profile, debugs };
        Some(starting.into_iter().map(item).collect())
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
            DebuggerEvent::Failed(message) => notify_error(message.clone(), window, cx),
            DebuggerEvent::Log(line) => self.log(OutputSource::Debug, line.clone(), cx),
            DebuggerEvent::Changed(changed) => self.on_changed(changed, cx),
            DebuggerEvent::Ended(session, message, detached) => {
                self.on_session_ended(*session, message, *detached, cx);
                let is_over = !editor.read(cx).debugger().read(cx).is_active();
                if is_over && !self.is_restarting() {
                    editor.update(cx, |editor, cx| editor.set_debugging(false, window, cx));
                }
                self.update_running(cx);
            }
        }
    }

    /// Ends the program of the session, or keeps an eye on it if the debugger only let go of it.
    fn on_session_ended(
        &mut self,
        session: SessionId,
        message: &SharedString,
        detached: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        let programs = &mut self.run.programs;
        if let Some(at) = programs.iter().position(|it| it.session == Some(session)) {
            programs[at].session = None;
            programs[at].detached = detached;
            let is_restarting = programs[at].hot.as_ref().is_some_and(HotReload::is_restarting);
            if detached.is_none() && !is_restarting {
                let terminal = programs.remove(at).terminal;
                terminal.update(cx, |terminal, cx| terminal.finish(message.clone(), cx));
            }
        }
        let outside = &mut self.run.outside;
        if let Some(at) = outside.iter().position(|it| it.session == Some(session)) {
            outside[at].session = None;
            outside[at].detached = detached;
            if detached.is_none() {
                outside.remove(at).finish(message);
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
    pub(super) fn cursor_line(&self, cx: &gpui_kit::App) -> Option<(PathBuf, usize)> {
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
}

pub(super) fn write_text(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)
}
