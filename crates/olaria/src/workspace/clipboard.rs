//! "Copiar", "Recortar" and "Colar" in the tree.

use gpui_kit::{AppContext as _, Context, Entity, Window};
use olaria_core::files::copy_into;

use super::{Workspace, new_folder::reveal_created, new_item::folder_of, notify_error};
use crate::views::editor::{Clip, EditorView, Target, TargetKind};

impl Workspace {
    pub(super) fn copy_item(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        if !matches!(target.kind, TargetKind::File | TargetKind::Folder) {
            return;
        }
        let explorer = editor.read(cx).explorer().clone();
        explorer.update(cx, |explorer, cx| explorer.set_clipboard(Clip::Copy(target.path), cx));
    }

    /// Keeps the item to move it on "Colar"; until then it is shown faded.
    pub(super) fn cut_item(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        if !matches!(target.kind, TargetKind::File | TargetKind::Folder) {
            return;
        }
        let explorer = editor.read(cx).explorer().clone();
        explorer.update(cx, |explorer, cx| explorer.set_clipboard(Clip::Cut(target.path), cx));
    }

    /// Pastes into the folder clicked, or into the folder of the file clicked.
    pub(super) fn paste_item(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A `.sln` file is not a folder: nothing to paste into.
        let Some(dest) = folder_of(&target).filter(|dest| dest.is_dir()) else { return };
        let explorer = editor.read(cx).explorer().clone();
        let Some(clip) = explorer.read(cx).clipboard().cloned() else { return };
        if !clip.path().exists() {
            explorer.update(cx, |explorer, cx| explorer.clear_clipboard(cx));
            return notify_error("O item copiado não existe mais.", window, cx);
        }
        let source = match clip {
            Clip::Copy(source) => source,
            Clip::Cut(source) => return self.move_item(editor, source, dest, window, cx),
        };
        let copying = cx.background_spawn(async move { copy_into(&source, &dest) });
        let editor = editor.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let result = copying.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(path) => {
                    this.notify_created(std::slice::from_ref(&path), cx);
                    reveal_created(&editor, path, cx);
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }
}
