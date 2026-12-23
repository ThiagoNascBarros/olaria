//! "Colar" after "Recortar": moves the item and carries along its tabs, breakpoints and the C#
//! server.

use std::path::{Path, PathBuf};

use gpui_kit::{
    AppContext as _, Context, Entity, Window,
    component::{WindowExt as _, notification::Notification},
};
use olaria_core::{
    dotnet::msbuild::lists_compile_items,
    files::{ConflictChoice, MovePlan, move_to, plan_move},
};

use super::{Workspace, notify_error};
use crate::{
    dialogs::{ask_move_conflict, confirm_replace_losing_changes},
    views::editor::EditorView,
};

pub(super) const LISTED_BY_HAND: &str = "Este projeto lista os arquivos à mão; confira o .csproj.";

impl Workspace {
    /// Moves `source` into `dest`, asking first if the name is taken there.
    pub(super) fn move_item(
        &mut self,
        editor: &Entity<EditorView>,
        source: PathBuf,
        dest: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let explorer = editor.read(cx).explorer().downgrade();
        let trash = self.dirs.trash();
        let editor = editor.downgrade();
        // The plan reads the disk, so it is made in the background, before the window is updated.
        let planning = cx.background_spawn({
            let (source, dest) = (source.clone(), dest.clone());
            async move { plan_move(&source, &dest) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let existing = match planning.await {
                // Pasting where it already is only takes the mark off.
                MovePlan::Noop => {
                    explorer.update(cx, |explorer, cx| explorer.clear_clipboard(cx)).ok();
                    return;
                }
                MovePlan::Invalid(error) => {
                    this.update_in(cx, |_, window, cx| notify_error(error.to_string(), window, cx))
                        .ok();
                    return;
                }
                MovePlan::Move { .. } => None,
                MovePlan::Conflict { existing } => Some(existing),
            };
            let choice = match &existing {
                None => None,
                Some(existing) => {
                    let name = existing.file_name().unwrap_or_default().to_string_lossy();
                    match ask_move_conflict(&name, cx).await {
                        Some(choice) => Some(choice),
                        None => return,
                    }
                }
            };
            // "Substituir" closes the tabs of the replaced item: ask first if they have changes.
            if let (Some(ConflictChoice::Replace), Some(existing)) = (choice, &existing) {
                let unsaved = editor
                    .read_with(cx, |editor, cx| {
                        editor
                            .dirty(cx)
                            .iter()
                            .any(|panel| panel.read(cx).document().path().starts_with(existing))
                    })
                    .unwrap_or(false);
                if unsaved && !confirm_replace_losing_changes(cx).await {
                    return;
                }
            }
            let moving = cx.background_spawn({
                let (source, dest) = (source.clone(), dest.clone());
                async move {
                    let listed = [&source, &dest].iter().any(|path| listed_by_hand(path));
                    move_to(&source, &dest, choice, &trash).map(|to| (to, listed))
                }
            });
            let result = moving.await;
            this.update_in(cx, |this, window, cx| {
                let Some(editor) = editor.upgrade() else { return };
                let (to, listed) = match result {
                    Ok(moved) => moved,
                    Err(error) => return notify_error(error.to_string(), window, cx),
                };
                if choice == Some(ConflictChoice::Replace)
                    && let Some(existing) = &existing
                {
                    this.on_deleted(&editor, existing, window, cx);
                }
                this.on_moved(&editor, &source, &to, window, cx);
                if listed {
                    window.push_notification(Notification::warning(LISTED_BY_HAND), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn on_moved(
        &mut self,
        editor: &Entity<EditorView>,
        from: &Path,
        to: &Path,
        _: &mut Window,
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
        editor.update(cx, |editor, cx| {
            editor.explorer().update(cx, |explorer, cx| {
                explorer.clear_clipboard(cx);
                for dir in [from.parent(), to.parent()].into_iter().flatten() {
                    explorer.reload_dir(dir, cx);
                }
                explorer.reveal(to.to_path_buf(), cx);
            });
        });
        self.schedule_session_save(cx);
    }
}

/// Whether the project around `path` lists its files by hand. Runs on a background thread.
pub(super) fn listed_by_hand(path: &Path) -> bool {
    let Some(project) = project_around(path) else { return false };
    lists_compile_items(&project)
}

/// The `.csproj` in `path` or in the nearest folder above it.
fn project_around(path: &Path) -> Option<PathBuf> {
    path.ancestors().filter(|dir| dir.is_dir()).find_map(|dir| {
        let entries = std::fs::read_dir(dir).ok()?;
        entries.flatten().map(|entry| entry.path()).find(|file| {
            file.extension().is_some_and(|extension| extension == "csproj") && file.is_file()
        })
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn finds_the_project_around_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Loja");
        fs::create_dir_all(project.join("Modelos")).unwrap();
        fs::write(project.join("Loja.csproj"), "<Project />").unwrap();
        fs::write(project.join("Modelos/Pedido.cs"), "").unwrap();
        let found = project_around(&project.join("Modelos/Pedido.cs"));
        assert_eq!(found, Some(project.join("Loja.csproj")));
        assert!(listed_by_hand(&project.join("Modelos")), "sem Sdk: lista à mão");
        fs::write(project.join("Loja.csproj"), "<Project Sdk=\"Microsoft.NET.Sdk\" />").unwrap();
        assert!(!listed_by_hand(&project.join("Modelos")));
    }
}
