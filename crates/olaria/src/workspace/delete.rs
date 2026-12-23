//! "Excluir" (Delete) in the tree: to the user's trash, after confirming.

use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, Context, Entity, Window, component::WindowExt as _};
use olaria_core::files::{TrashOutcome, count_files, delete_permanently};

use super::{Workspace, notify_error};
use crate::{
    dialogs::{confirm_delete, confirm_delete_permanently, confirm_losing_changes},
    views::editor::{EditorView, Target, TargetKind},
};

impl Workspace {
    pub(super) fn delete_item(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(target.kind, TargetKind::File | TargetKind::Folder) {
            return;
        }
        if window.has_active_dialog(cx) {
            return;
        }
        let path = target.path;
        let is_folder = target.kind == TargetKind::Folder;
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
        let name = name.unwrap_or_default();
        let trash = self.dirs.trash();
        let editor = editor.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let count = match is_folder {
                true => {
                    let folder = path.clone();
                    Some(cx.background_spawn(async move { count_files(&folder) }).await)
                }
                false => None,
            };
            if !confirm_delete(&name, count, cx).await {
                return;
            }
            let unsaved = editor
                .read_with(cx, |editor, cx| {
                    editor
                        .dirty(cx)
                        .iter()
                        .any(|panel| panel.read(cx).document().path().starts_with(&path))
                })
                .unwrap_or(false);
            if unsaved && !confirm_losing_changes(cx).await {
                return;
            }
            let trashing = cx.background_spawn({
                let path = path.clone();
                async move { trash.put(&path) }
            });
            let result = match trashing.await {
                Ok(TrashOutcome::Trashed(_)) => Ok(()),
                Ok(TrashOutcome::OtherFilesystem) => {
                    if !confirm_delete_permanently(&name, cx).await {
                        return;
                    }
                    let path = path.clone();
                    cx.background_spawn(async move { delete_permanently(&path) }).await
                }
                Err(error) => Err(error),
            };
            // A failure closes nothing: the file is still there.
            if let Err(error) = result {
                cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
                return;
            }
            this.update_in(cx, |this, window, cx| {
                let Some(editor) = editor.upgrade() else { return };
                this.on_deleted(&editor, &path, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Closes the tabs of what was deleted, without asking again, and forgets its breakpoints.
    pub(super) fn on_deleted(
        &mut self,
        editor: &Entity<EditorView>,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        editor.update(cx, |editor, cx| {
            let gone: Vec<_> = editor
                .documents()
                .filter(|panel| panel.read(cx).document().path().starts_with(path))
                .cloned()
                .collect();
            for panel in &gone {
                editor.remove_document(panel, window, cx);
            }
            editor.debugger().update(cx, |debugger, cx| debugger.forget_under(path, cx));
            editor.bookmarks().update(cx, |store, cx| store.forget_under(path, cx));
            editor.explorer().update(cx, |explorer, cx| {
                if let Some(parent) = path.parent() {
                    explorer.reload_dir(parent, cx);
                }
            });
        });
        if let Some((language, _)) = &self.language {
            language.read(cx).did_delete_files(&[PathBuf::from(path)]);
        }
        self.schedule_session_save(cx);
    }
}
