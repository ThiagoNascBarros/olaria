//! "Adicionar novo item" from the tree: the dialog, its preview and creating the files.

use std::path::{Path, PathBuf};

use gpui_kit::{
    AppContext as _, Context, Entity, ParentElement as _, Window, component::WindowExt as _,
};
use olaria_core::dotnet::{
    items::{self, NewItem, TemplateId},
    msbuild::project_traits,
};

use super::{Open, Workspace};
use crate::{
    theme::ui_px,
    views::{
        editor::{EditorView, Target, TargetKind},
        new_item::{NewItemEvent, NewItemView, Offer},
    },
};

/// Where the new item goes and what decides its namespace.
#[derive(Debug, Clone)]
pub(super) struct Destination {
    folder: PathBuf,
    project: Option<PathBuf>,
    sdk_version: Option<String>,
}

impl Destination {
    fn item(&self, template: TemplateId, name: String) -> NewItem {
        NewItem {
            template,
            name,
            folder: self.folder.clone(),
            project: self.project.clone(),
            sdk_version: self.sdk_version.clone(),
        }
    }
}

/// Folder a command adds to: the project's own folder, or the folder clicked.
pub(super) fn folder_of(target: &Target) -> Option<PathBuf> {
    match target.kind {
        TargetKind::Project => target.path.parent().map(Path::to_path_buf),
        TargetKind::Folder | TargetKind::Solution => Some(target.path.clone()),
        TargetKind::File => target.path.parent().map(Path::to_path_buf),
        TargetKind::SolutionFolder | TargetKind::MissingProject => None,
    }
}

impl Workspace {
    pub(super) fn show_new_item(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = folder_of(&target) else { return };
        let root = editor.read(cx).solution().root.clone();
        // Only the part from the solution down, as the tree shows it: "Loja / Loja.Cli / Modelos".
        let base = root.parent().unwrap_or(&root);
        let relative = folder.strip_prefix(base).unwrap_or(&folder);
        let location = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" / ");
        let dotnet = self.dotnet.clone();
        let preparing = cx.background_spawn({
            let (folder, project) = (folder.clone(), target.project.clone());
            async move {
                let traits = project.as_deref().map(project_traits).unwrap_or_default();
                let offers: Vec<Offer> = items::available(&traits)
                    .into_iter()
                    .map(|template| Offer {
                        template,
                        suggested: items::suggest_name(template, &folder),
                    })
                    .collect();
                let sdk_version = dotnet.sdk_version(&folder).ok().map(|version| version.full);
                (offers, Destination { folder, project, sdk_version })
            }
        });
        let editor = editor.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let (offers, destination) = preparing.await;
            this.update_in(cx, |this, window, cx| {
                let Some(editor) = editor.upgrade() else { return };
                let view = cx.new(|cx| NewItemView::new(offers, location, window, cx));
                let subscription =
                    cx.subscribe_in(&view, window, move |this, view, event, window, cx| {
                        this.on_new_item_event(&editor, view, &destination, event, window, cx);
                    });
                this.new_item = Some(Open {
                    view: view.clone(),
                    _subscription: subscription,
                    session_observer: None,
                });
                let content = view.clone();
                window.open_dialog(cx, move |dialog, _, cx| {
                    dialog
                        .w(ui_px(1040., cx))
                        .overlay_closable(false)
                        // Enter belongs to the view: the dialog only closes once the file exists.
                        .on_ok(|_, _, _| false)
                        .title("Adicionar novo item")
                        .child(content.clone())
                });
                // The first preview, for the model already chosen.
                view.update(cx, |view, cx| {
                    if let Some(template) = view.selected() {
                        let name = view.name(cx);
                        cx.emit(NewItemEvent::Preview { template, name });
                    }
                });
            })
            .ok();
        })
        .detach();
    }

    fn on_new_item_event(
        &mut self,
        editor: &Entity<EditorView>,
        view: &Entity<NewItemView>,
        destination: &Destination,
        event: &NewItemEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            NewItemEvent::Preview { template, name } => {
                let item = destination.item(*template, name.clone());
                let planning = cx.background_spawn(async move { item.plan() });
                let view = view.downgrade();
                // Replacing the task cancels the previous preview, whatever order the answers come in.
                self.new_item_preview = Some(cx.spawn(async move |_, cx| {
                    let plan = planning.await;
                    view.update(cx, |view, cx| match plan {
                        Ok(plan) => {
                            let text = plan
                                .files
                                .first()
                                .map(|(_, text)| text.clone())
                                .unwrap_or_default();
                            view.set_preview(text, cx);
                        }
                        Err(error) => view.set_error(Some(error.to_string()), cx),
                    })
                    .ok();
                }));
            }
            NewItemEvent::Create { template, name } => {
                let item = destination.item(*template, name.clone());
                let creating = cx.background_spawn(async move { item.create() });
                let (view, editor) = (view.downgrade(), editor.downgrade());
                cx.spawn_in(window, async move |this, cx| {
                    let created = creating.await;
                    this.update_in(cx, |this, window, cx| match created {
                        Ok(paths) => {
                            this.new_item = None;
                            this.new_item_preview = None;
                            window.close_dialog(cx);
                            if let Some(editor) = editor.upgrade() {
                                this.on_item_created(&editor, paths, window, cx);
                            }
                        }
                        Err(error) => {
                            let message = error.to_string();
                            view.update(cx, |view, cx| view.set_error(Some(message), cx)).ok();
                        }
                    })
                    .ok();
                })
                .detach();
            }
            NewItemEvent::Cancel => {
                self.new_item = None;
                window.close_dialog(cx);
            }
        }
    }

    /// Shows the new files: the tree reads their folder and selects the first, which opens in a tab.
    fn on_item_created(
        &mut self,
        editor: &Entity<EditorView>,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = paths.first().cloned() else { return };
        self.notify_created(&paths, cx);
        let explorer = editor.read(cx).explorer().clone();
        explorer.update(cx, |explorer, cx| {
            for folder in paths.iter().filter_map(|path| path.parent()) {
                explorer.reload_dir(folder, cx);
            }
            explorer.reveal(first.clone(), cx);
        });
        self.open_file(editor, first, None, window, cx);
    }

    /// The C# server learns about new files right away, instead of waiting for the watcher.
    pub(super) fn notify_created(&self, paths: &[PathBuf], cx: &mut Context<Self>) {
        if let Some((language, _)) = &self.language {
            language.read(cx).did_create_files(paths);
        }
    }
}
