//! Connects the merge editor to the repository (OLARIA-060).

use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, AsyncWindowContext, Context, Entity, WeakEntity, Window};
use olaria_core::vcs::git::{GitError, Repository};

use super::{Workspace, notify_error};
use crate::{
    dialogs::{Choice, Tone, ask},
    views::editor::EditorView,
};

impl Workspace {
    /// `path` may be from the root of the repository or of the file system.
    pub(super) fn open_merge(
        &mut self,
        editor: &Entity<EditorView>,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.git_repository().cloned() else { return };
        let Some(path) = repository.relative(&repository.root().join(path)) else { return };
        // One that is open has what was already solved.
        if editor.update(cx, |editor, cx| editor.activate_merge(&path, window, cx)) {
            return;
        }
        let file = path.clone();
        let reading = cx.background_spawn(async move { repository.conflict(&file) });
        let editor = editor.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let conflict = reading.await;
            cx.update(|window, cx| match conflict {
                Ok(conflict) => {
                    editor
                        .update(cx, |editor, cx| editor.show_merge(path, conflict, window, cx))
                        .ok();
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Runs what solves a conflict, and closes its editor if it works.
    pub(super) fn finish_merge(
        &mut self,
        busy: &'static str,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        finish: impl FnOnce(&Repository, &Path) -> Result<(), GitError> + Send + 'static,
    ) {
        if self.is_git_running() {
            return;
        }
        self.git.merging = Some(path.clone());
        self.run_git(busy, false, window, cx, move |git| finish(git, &path));
    }

    /// Asks before losing what was solved and not accepted. `true` if it is safe to close.
    pub(super) async fn confirm_merges(
        this: &WeakEntity<Self>,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let names = this.read_with(cx, |this, cx| {
            this.editor().map(|editor| editor.read(cx).changed_merges(cx)).unwrap_or_default()
        });
        let message = match names.as_deref() {
            Ok([]) | Err(_) => return true,
            Ok([name]) => format!("A mesclagem de {name} ainda não foi aceita e será perdida."),
            Ok(many) => {
                format!("{} mesclagens ainda não foram aceitas e serão perdidas.", many.len())
            }
        };
        let choices = vec![
            Choice::new("Cancelar", Tone::Neutral, false),
            Choice::new("Fechar sem aceitar", Tone::Danger, true),
        ];
        ask("Perder a mesclagem?", message, choices, cx).await.unwrap_or(false)
    }
}
