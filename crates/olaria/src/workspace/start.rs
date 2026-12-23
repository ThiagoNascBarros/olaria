//! Start screen: recent solutions and opening a solution.

use std::{io, path::PathBuf};

use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Entity, PathPromptOptions, WeakEntity, Window,
};
use jiff::Timestamp;
use olaria_core::{
    config::{recent::RecentStore, session::Session},
    diagnostics::tools::Toolbox,
    dotnet::solution::{Solution, SolutionError},
};

use super::{Open, Screen, Workspace, notify_error, run::RunState};
use crate::{
    dialogs::{Choice, Tone, ask},
    integrations::{debugger::Debugger, diagnostics::Diagnostics},
    views::{
        editor::EditorView,
        start::{StartEvent, StartView},
    },
};

impl Workspace {
    pub(super) fn on_start_event(
        &mut self,
        _: &Entity<StartView>,
        event: &StartEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            StartEvent::Open(path) => self.open_solution(path.clone(), window, cx),
            StartEvent::NewProject => self.show_new_project(window, cx),
            StartEvent::Clone => self.show_clone(window, cx),
            StartEvent::OpenProject => self.pick_and_open(false, window, cx),
            StartEvent::OpenFolder => self.pick_and_open(true, window, cx),
            StartEvent::SetPinned(path, pinned) => {
                let (path, pinned) = (path.clone(), *pinned);
                self.update_recents(move |recents| recents.set_pinned(&path, pinned), window, cx);
            }
            StartEvent::Remove(path) => {
                let path = path.clone();
                self.update_recents(move |recents| recents.remove(&path), window, cx);
            }
        }
    }

    pub(super) fn refresh_recents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_recents(|_| Ok(()), window, cx);
    }

    /// Applies the change and reloads the list, all off the UI thread.
    pub(super) fn update_recents(
        &mut self,
        change: impl FnOnce(&RecentStore) -> io::Result<()> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.recents_revision += 1;
        let revision = self.recents_revision;
        let recents = self.recents.clone();
        let task = cx.background_spawn(async move {
            change(&recents)?;
            recents.list()
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(_) if this.recents_revision != revision => {}
                Ok(entries) => this.start.update(cx, |start, cx| start.set_entries(entries, cx)),
                Err(error) => {
                    let message = format!("Não foi possível atualizar os recentes: {error}");
                    notify_error(message, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn pick_and_open(
        &mut self,
        folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: Some("Abrir".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = paths.await;
            this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        this.open_solution(path, window, cx);
                    }
                }
                Ok(Err(error)) => notify_error(format!("{error:#}"), window, cx),
                Ok(Ok(None)) | Err(_) => {}
            })
            .ok();
        })
        .detach();
    }

    /// Opens a solution, a project or a folder in place of whatever is open.
    pub fn open_solution(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            Self::load_solution(this, path, cx).await;
        })
        .detach();
    }

    pub(super) async fn load_solution(
        this: WeakEntity<Self>,
        path: PathBuf,
        cx: &mut AsyncWindowContext,
    ) -> Option<Entity<EditorView>> {
        let solution = cx.background_spawn({
            let path = path.clone();
            async move { Solution::open(&path) }
        });
        let solution = match solution.await {
            Ok(solution) => solution,
            Err(SolutionError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                Self::offer_to_forget(this, path, cx).await;
                return None;
            }
            Err(error) => {
                cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
                return None;
            }
        };
        if !Self::confirm_unsaved(&this, cx).await {
            return None;
        }
        let editor = this.update_in(cx, |this, window, cx| {
            this.finish_session(cx);
            this.last_session = Session::default();
            let opened = solution.path.clone();
            this.update_recents(
                move |recents| recents.touch(&opened, Timestamp::now()),
                window,
                cx,
            );
            let debugger = cx.new(|_| Debugger::new(&this.dirs));
            let debugging = cx.subscribe_in(&debugger, window, Self::on_debugger_event);
            let toolbox = Toolbox::new(&this.dirs.tools_dir());
            let diagnostics = cx.new(|cx| {
                let (debugger, dotnet) = (debugger.clone(), this.dotnet.clone());
                Diagnostics::new(debugger, toolbox, dotnet, &solution.root, cx)
            });
            this.profiling = Default::default();
            let editor = cx.new(|cx| EditorView::new(solution, debugger, diagnostics, window, cx));
            let subscription = cx.subscribe_in(&editor, window, Self::on_editor_event);
            // The tree requests the first folders when created, before this subscription exists.
            let explorer = editor.read(cx).explorer().clone();
            explorer.update(cx, |explorer, cx| explorer.reload(cx));
            this.editor = Some(Open {
                view: editor.clone(),
                _subscription: subscription,
                session_observer: None,
            });
            let settings = this.settings.clone();
            editor.update(cx, |editor, cx| editor.set_settings(settings, window, cx));
            this.run = RunState { _debugger: Some(debugging), ..RunState::default() };
            this.start_language(&editor, cx);
            this.discover_tests(cx);
            this.dependencies = Default::default();
            this.refresh_dependencies(cx);
            this.configs = Default::default();
            this.load_configs(cx);
            this.load_sdk(&editor, cx);
            this.start_git(window, cx);
            this.show(Screen::Editor, window, cx);
            editor
        });
        let editor = editor.ok()?;
        if !Self::restore_session(&this, &editor, cx).await {
            // Without the watcher, the session that could not be read is not overwritten either.
            return Some(editor);
        }
        this.update(cx, |this, cx| {
            // Only now: before this, the saved session would be replaced with an empty one.
            let observer = cx.observe(&editor, |this, _, cx| {
                this.schedule_session_save(cx);
                this.update_problem_files(cx);
            });
            // Another solution may have been opened while this one was being restored.
            if let Some(open) = this.editor.as_mut().filter(|open| open.view == editor) {
                open.session_observer = Some(observer);
            }
            this.scan_tasks(cx);
        })
        .ok()?;
        Some(editor)
    }

    pub(super) async fn offer_to_forget(
        this: WeakEntity<Self>,
        path: PathBuf,
        cx: &mut AsyncWindowContext,
    ) {
        let remove = ask(
            "Projeto não encontrado",
            format!("{} não existe mais. Remover da lista de recentes?", path.display()),
            vec![
                Choice::new("Manter", Tone::Neutral, false),
                Choice::new("Remover", Tone::Primary, true),
            ],
            cx,
        );
        if remove.await == Some(true) {
            this.update_in(cx, |this, window, cx| {
                this.update_recents(move |recents| recents.remove(&path), window, cx);
            })
            .ok();
        }
    }
}
