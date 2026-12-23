//! Refactorings (OLARIA-043): asks for one, shows what it changes when it goes beyond a file, and
//! applies it to the open tabs and to the disk, or to neither.

use std::path::{Path, PathBuf};

use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement, SharedString, Stateful, Window,
    component::{WindowExt as _, notification::Notification},
};
use olaria_core::{
    editing::document::{Document, LineEnding},
    language::{
        edit_plan::{self, EditPlan, FileKind, FilePlan, Operation, PlanError},
        refactoring::Refactoring,
    },
};

use super::{
    Workspace,
    moving::{LISTED_BY_HAND, listed_by_hand},
    notify_error,
    replace::changed_span,
};
use crate::{
    actions::Refactor,
    integrations::language::{FileEdits, plan},
    views::editor::{DocumentPanel, EditorView, RefactorPreviewEvent, RefactorRequest},
};

const CHANGED: &str = "O código mudou durante o pedido. Tente outra vez.";

type Refactored = anyhow::Result<Option<EditPlan>>;

impl Workspace {
    pub(super) fn refactor_actions(
        root: Stateful<gpui_kit::Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        root.on_action(cx.listener(|this, action: &Refactor, window, cx| {
            this.refactor(action.0, window, cx);
        }))
    }

    pub(super) fn on_refactor_request(
        &mut self,
        request: &RefactorRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match request.clone() {
            RefactorRequest::Run(refactoring) => self.refactor(refactoring, window, cx),
            RefactorRequest::Apply(title, operations, before) => {
                let planning = plan(operations, before, cx);
                cx.spawn_in(window, async move |this, cx| {
                    let planned = planning.await.map(Some);
                    this.update_in(cx, |this, window, cx| {
                        this.on_planned(title, None, planned, false, window, cx);
                    })
                    .ok();
                })
                .detach();
            }
            RefactorRequest::Rename { name, preview } => {
                self.rename_to_typed(name, preview, window, cx);
            }
        }
    }

    pub(super) fn on_refactor_preview(
        &mut self,
        event: &RefactorPreviewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        editor.update(cx, |editor, cx| editor.close_refactor_preview(window, cx));
        if let RefactorPreviewEvent::Apply(plan) = event {
            self.apply_plan(plan.clone(), None, window, cx);
        }
    }

    fn refactor(&mut self, refactoring: Refactoring, window: &mut Window, cx: &mut Context<Self>) {
        let Some((language, panel)) = self.language_target(window, cx) else { return };
        let asking = language.update(cx, |language, cx| language.refactor(refactoring, &panel, cx));
        let Some(asking) = asking else { return };
        cx.spawn_in(window, async move |this, cx| {
            let planned = asking.await;
            this.update_in(cx, |this, window, cx| {
                let title = refactoring.label().into();
                this.on_planned(title, Some(refactoring), planned, false, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// `F2`: the field over the symbol. `Enter` comes back as [`RefactorRequest::Rename`].
    pub(super) fn rename_symbol(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, panel)) = self.language_target(window, cx) else { return };
        if !window.has_active_dialog(cx) {
            panel.update(cx, |panel, cx| panel.start_rename(window, cx));
        }
    }

    fn rename_to_typed(
        &mut self,
        name: String,
        preview: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((language, panel)) = self.language_target(window, cx) else { return };
        let title = format!("Renomear {} para {name}", panel.read(cx).word_at_cursor(cx));
        let before = language.read(cx).open_texts(cx);
        let Some(request) = language.read(cx).rename(&panel, name, cx) else { return };
        cx.spawn_in(window, async move |this, cx| {
            let planned: Refactored = async {
                let operations = edits(request.await?);
                Ok(Some(cx.update(|_, cx| plan(operations, before, cx))?.await?))
            }
            .await;
            this.update_in(cx, |this, window, cx| {
                // Many files are the usual for a rename, so only a request shows them first.
                match (planned, preview) {
                    (Ok(Some(plan)), false) => this.apply_plan(plan, None, window, cx),
                    (planned, _) => {
                        this.on_planned(title.into(), None, planned, true, window, cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Shows the plan or applies it, by its reach and by the option.
    fn on_planned(
        &mut self,
        title: SharedString,
        refactoring: Option<Refactoring>,
        planned: Refactored,
        preview: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plan = match planned {
            Ok(Some(plan)) if !plan.is_empty() => plan,
            Ok(_) => {
                let message = format!("{title}: o C# não tem o que mudar aqui.");
                return window.push_notification(Notification::warning(message), cx);
            }
            Err(error) => return notify_error(error.to_string(), window, cx),
        };
        let asks = preview || (plan.is_wide() && self.settings.language.preview_refactorings);
        let Some(editor) = self.editor().filter(|_| asks).cloned() else {
            return self.apply_plan(plan, refactoring, window, cx);
        };
        editor.update(cx, |editor, cx| editor.show_refactor_preview(title, plan, window, cx));
    }

    /// Writes the closed files, all or none, and then edits the open ones, each as one undo step.
    pub(super) fn apply_plan(
        &mut self,
        plan: EditPlan,
        refactoring: Option<Refactoring>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let mut open: Vec<(Entity<DocumentPanel>, FilePlan)> = Vec::new();
        let mut closed = Vec::new();
        for file in plan.files.iter().cloned() {
            match editor.read(cx).find(file.source(), cx) {
                Some(panel) => {
                    if *panel.read(cx).text(cx) != *file.before {
                        return notify_error(CHANGED, window, cx);
                    }
                    // Its place changes on disk, but its text in the tab.
                    if matches!(file.kind, FileKind::Moved { .. }) {
                        closed.push(FilePlan { changes: Vec::new(), ..file.clone() });
                    }
                    open.push((panel, file));
                }
                None => closed.push(file),
            }
        }
        if closed.is_empty() {
            return self.edit_open(open, &plan, refactoring, window, cx);
        }
        // New files follow the line endings of the one they come from.
        let origin = plan.files.iter().find(|file| file.kind != FileKind::Created);
        let origin = origin.map(|file| file.source().to_path_buf());
        let writing =
            cx.background_spawn(
                async move { write(&closed, origin).map(|by_hand| (closed, by_hand)) },
            );
        cx.spawn_in(window, async move |this, cx| {
            let written = writing.await;
            this.update_in(cx, |this, window, cx| match written {
                Ok((written, by_hand)) => {
                    if by_hand {
                        let notice = Notification::warning(LISTED_BY_HAND);
                        window.push_notification(notice, cx);
                    }
                    this.on_written(&editor, &written, cx);
                    this.edit_open(open, &plan, refactoring, window, cx);
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    fn edit_open(
        &mut self,
        open: Vec<(Entity<DocumentPanel>, FilePlan)>,
        plan: &EditPlan,
        refactoring: Option<Refactoring>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let single = open.len() == 1;
        for (panel, file) in open {
            let after = file.after();
            panel.update(cx, |panel, cx| {
                // Typed while the disk was being written.
                if *panel.text(cx) != *file.before {
                    return notify_error(CHANGED, window, cx);
                }
                let span = changed_span(&file.before, &after);
                let end = after.len() - (file.before.len() - span.end);
                panel.apply_edits(vec![(span.clone(), after[span.start..end].into())], window, cx);
                let name = refactoring.and_then(|refactoring| refactoring.made_up_name(plan));
                if let Some(at) = name.filter(|_| single) {
                    panel.start_rename_at(at, window, cx);
                }
            });
        }
    }

    /// Tabs, tree and server follow the files that were created or changed place.
    fn on_written(
        &mut self,
        editor: &Entity<EditorView>,
        files: &[FilePlan],
        cx: &mut Context<Self>,
    ) {
        let mut created = Vec::new();
        for file in files {
            match &file.kind {
                FileKind::Created => created.push(file.path.clone()),
                FileKind::Moved { from, .. } => self.follow_move(editor, from, &file.path, cx),
                FileKind::Changed => {}
            }
        }
        self.notify_created(&created, cx);
        let placed: Vec<_> = files.iter().filter(|it| it.kind != FileKind::Changed).collect();
        let explorer = editor.read(cx).explorer().clone();
        explorer.update(cx, |explorer, cx| {
            for file in &placed {
                let folders = [Some(file.source()), Some(file.path.as_path())];
                for folder in folders.into_iter().flatten().filter_map(Path::parent) {
                    explorer.reload_dir(folder, cx);
                }
            }
        });
    }

    fn follow_move(
        &mut self,
        editor: &Entity<EditorView>,
        from: &Path,
        to: &Path,
        cx: &mut Context<Self>,
    ) {
        editor.update(cx, |editor, cx| editor.remap_paths(from, to, cx));
        self.navigation.remap(from, to);
        if let Some((language, _)) = &self.language {
            language.update(cx, |language, cx| {
                language.did_rename_files(&[(from.to_path_buf(), to.to_path_buf())]);
                language.follow_rename(from, to, cx);
            });
        }
        self.schedule_session_save(cx);
    }
}

fn edits(files: FileEdits) -> Vec<Operation> {
    files.into_iter().map(|(path, edits)| Operation::Edit(path, edits)).collect()
}

/// Whether a project lists its files by hand, and so does not know of the new ones.
fn write(files: &[FilePlan], origin: Option<PathBuf>) -> Result<bool, PlanError> {
    let line_ending = origin
        .and_then(|path| Document::open(&path).ok())
        .map_or(LineEnding::Lf, |(document, _)| document.line_ending());
    edit_plan::write(files, line_ending)?;
    let mut placed = files.iter().filter(|file| file.kind != FileKind::Changed);
    Ok(placed.any(|file| listed_by_hand(&file.path)))
}
