//! Creating a new project.

use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Entity, PathPromptOptions, SharedString,
    WeakEntity, Window,
    component::{WindowExt as _, notification::Notification},
};
use olaria_core::dotnet::project::{Layout, NewProject as ProjectRequest};

use super::{Open, Screen, Workspace, notify_error};
use crate::views::{
    display_path,
    new_project::{CreateStatus, NewProjectEvent, NewProjectView},
};

impl Workspace {
    pub(super) fn show_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_project.is_none() {
            let home = self.dirs.home.clone();
            let view = cx.new(|cx| NewProjectView::new(home, window, cx));
            let subscription = cx.subscribe_in(&view, window, Self::on_new_project_event);
            self.new_project =
                Some(Open { view, _subscription: subscription, session_observer: None });
        }
        self.show(Screen::NewProject, window, cx);
        let Some(view) = self.new_project().cloned() else { return };
        view.update(cx, |view, cx| view.focus_name(window, cx));

        let (dotnet, home) = (self.dotnet.clone(), self.dirs.home.clone());
        let sdk = cx.background_spawn(async move { dotnet.sdk_version(&home) });
        cx.spawn(async move |_, cx| {
            let sdk = sdk.await.map_err(|error| SharedString::from(error.to_string()));
            view.update(cx, |view, cx| view.set_sdk(sdk, cx));
        })
        .detach();
    }

    pub(super) fn on_new_project_event(
        &mut self,
        view: &Entity<NewProjectView>,
        event: &NewProjectEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            NewProjectEvent::Cancel => self.leave_new_project(window, cx),
            NewProjectEvent::Browse => self.pick_location(view.clone(), window, cx),
            NewProjectEvent::Create(project) => match view.read(cx).adding_to().cloned() {
                Some(adding) => {
                    self.create_in_solution(view.clone(), project.clone(), adding, window, cx);
                }
                None => self.create_project(view.clone(), project.clone(), window, cx),
            },
        }
    }

    pub(super) fn leave_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_project = None;
        let screen = if self.editor.is_some() { Screen::Editor } else { Screen::Start };
        self.show(screen, window, cx);
    }

    pub(super) fn pick_location(
        &mut self,
        view: Entity<NewProjectView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Escolher".into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            let picked = paths.await;
            cx.update(|window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        view.update(cx, |view, cx| view.set_location(path, window, cx));
                    }
                }
                Ok(Err(error)) => notify_error(format!("{error:#}"), window, cx),
                Ok(Ok(None)) | Err(_) => {}
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn create_project(
        &mut self,
        view: Entity<NewProjectView>,
        project: ProjectRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        view.update(cx, |view, cx| {
            view.set_status(CreateStatus::Running("Iniciando o dotnet...".into()), cx);
        });
        let dotnet = self.dotnet.clone();
        let (sender, lines) = async_channel::unbounded();
        let creation = cx.background_spawn(async move {
            project.create(&dotnet, &|line| {
                sender.try_send(line).ok();
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let mut log = Vec::new();
            while let Ok(line) = lines.recv().await {
                log.push(line.clone());
                view.update(cx, |view, cx| {
                    view.set_status(CreateStatus::Running(line.into()), cx);
                });
            }
            match creation.await {
                Ok(layout) => Self::open_created(this, layout, log, cx).await,
                Err(error) => view.update(cx, |view, cx| {
                    view.set_status(CreateStatus::Failed(error.to_string().into()), cx);
                }),
            }
        })
        .detach();
    }

    pub(super) async fn open_created(
        this: WeakEntity<Self>,
        layout: Layout,
        log: Vec<String>,
        cx: &mut AsyncWindowContext,
    ) {
        let editor = Self::load_solution(this.clone(), layout.solution_file.clone(), cx).await;
        this.update_in(cx, |this, window, cx| {
            this.new_project = None;
            let message =
                format!("Projeto criado em {}", display_path(&layout.root, &this.dirs.home));
            let Some(editor) = editor else {
                // The project exists, but the user chose to keep what was open.
                window.push_notification(Notification::success(message), cx);
                this.refresh_recents(window, cx);
                return this.leave_new_project(window, cx);
            };
            editor.read(cx).output().clone().update(cx, |output, cx| {
                for line in log {
                    output.push(line, cx);
                }
                output.push(message, cx);
            });
            this.open_file(&editor, layout.project_dir.join("Program.cs"), None, window, cx);
        })
        .ok();
    }
}
