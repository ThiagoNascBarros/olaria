//! Creating a new project.

use std::{sync::Arc, time::Duration};

use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Entity, PathPromptOptions, SharedString, Task,
    WeakEntity, Window,
    component::{WindowExt as _, notification::Notification},
};
use olaria_core::dotnet::{
    project::{Layout, NewProject as ProjectRequest},
    templates::{
        self,
        discovery::{self, Catalog},
        recent::RecentTemplates,
    },
};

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
        view.update(cx, |view, cx| view.focus_search(window, cx));
        self.send_recent_templates(&view, cx);

        let (dotnet, home) = (self.dotnet.clone(), self.dirs.home.clone());
        let cached = self.templates.catalog.clone();
        // Reading the packages takes about 100 ms: never on the interface thread.
        let loading = cx.background_spawn(async move {
            let sdk = dotnet.sdk_version(&home);
            let catalog = discovery::refresh(&dotnet, &home, &home, cached.as_deref());
            (sdk, catalog)
        });
        cx.spawn(async move |this, cx| {
            let (sdk, catalog) = loading.await;
            let sdk = sdk.map_err(|error| SharedString::from(error.to_string()));
            let catalog = catalog.map(Arc::new);
            this.update(cx, |this, _| {
                if let Ok(catalog) = &catalog {
                    this.templates.catalog = Some(catalog.clone());
                }
            })
            .ok();
            view.update(cx, |view, cx| {
                view.set_sdk(sdk, cx);
                let templates = catalog
                    .map(|catalog| match catalog.templates.is_empty() {
                        true => vec![templates::builtin_console()],
                        false => catalog.templates.clone(),
                    })
                    .map_err(|error| SharedString::from(error.to_string()));
                view.set_catalog(templates, cx);
            });
        })
        .detach();
    }

    fn send_recent_templates(&self, view: &Entity<NewProjectView>, cx: &mut Context<Self>) {
        let recents = self.templates.recents.list().unwrap_or_default();
        view.update(cx, |view, cx| view.set_recents(recents, cx));
    }

    fn on_pin_template(
        &mut self,
        view: &Entity<NewProjectView>,
        identity: &str,
        pinned: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let recents = &self.templates.recents;
        let result = match pinned {
            Some(pinned) => recents.set_pinned(identity, pinned),
            None => recents.remove(identity),
        };
        if let Err(error) = result {
            notify_error(
                format!("Não foi possível guardar os modelos recentes: {error}"),
                window,
                cx,
            );
        }
        self.send_recent_templates(view, cx);
    }

    /// `dotnet new --dry-run` for the second screen, a little after the last key.
    fn dry_run(
        &mut self,
        view: &Entity<NewProjectView>,
        request: ProjectRequest,
        cx: &mut Context<Self>,
    ) {
        let dotnet = self.dotnet.clone();
        let view = view.clone();
        self.templates.dry_run = cx.spawn(async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let name = request.name.clone();
            let files = cx
                .background_spawn(async move { request.dry_run(&dotnet) })
                .await
                .map_err(|error| SharedString::from(error.to_string()));
            view.update(cx, |view, cx| view.set_dry_run(name, files, cx));
        });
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
            NewProjectEvent::DryRun(project) => self.dry_run(view, project.clone(), cx),
            NewProjectEvent::Pin { identity, pinned } => {
                self.on_pin_template(view, identity, Some(*pinned), window, cx);
            }
            NewProjectEvent::ForgetRecent(identity) => {
                self.on_pin_template(view, identity, None, window, cx);
            }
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
        self.remember_template(&project);
        let request = project.clone();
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
                Ok(layout) => {
                    let main = request.main_file(&layout);
                    Self::open_created(this, layout, main, log, cx).await;
                }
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
        main: Option<std::path::PathBuf>,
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
                use crate::views::editor::OutputSource::General;
                for line in log {
                    output.push(General, line, cx);
                }
                output.push(General, message, cx);
                output.show(General, cx);
            });
            if let Some(main) = main {
                this.open_file(&editor, main, None, window, cx);
            }
        })
        .ok();
    }
}

/// Catalog read once per SDK and package folders, and the recent templates.
pub(super) struct Templates {
    pub(super) catalog: Option<Arc<Catalog>>,
    pub(super) recents: RecentTemplates,
    dry_run: Task<()>,
}

impl Templates {
    pub(super) fn new(file: std::path::PathBuf) -> Self {
        Self { catalog: None, recents: RecentTemplates::new(file), dry_run: Task::ready(()) }
    }
}

impl Workspace {
    /// The template goes to the top of "Modelos de projeto recentes", even if creating fails
    /// afterwards, as in Visual Studio.
    pub(super) fn remember_template(&self, project: &ProjectRequest) {
        let now = jiff::Timestamp::now();
        self.templates.recents.touch(&project.template.identity, now).ok();
    }
}
