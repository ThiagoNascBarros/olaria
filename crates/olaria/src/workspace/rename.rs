//! "Renomear" (F2) in the tree: the file or folder, and in C# the type with the file's name.

use std::{
    cell::RefCell,
    collections::HashSet,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Entity, WeakEntity, Window,
    component::{WindowExt as _, notification::Notification},
};
use olaria_core::{
    dotnet::types::{is_identifier, primary_type_matches},
    files::{child_names, remap, rename, validate_file_name},
};

use super::{Workspace, notify_error};
use crate::{
    dialogs::{Validate, ask_rename_type},
    integrations::language::{FileEdits, OpenTexts},
    views::editor::{EditorView, NamePlace, NameRequest, OnName, Target, TargetKind},
};

const NOT_UPDATED: &str = "O C# ainda está carregando; as referências não foram atualizadas.";

/// What renaming changes besides the file itself.
#[derive(Default)]
struct Plan {
    edits: Option<(FileEdits, OpenTexts)>,
    /// The server did not answer: the references stay as they were.
    warn: bool,
}

impl Workspace {
    pub(super) fn rename_item(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(target.kind, TargetKind::File | TargetKind::Folder) {
            return;
        }
        let from = target.path.clone();
        let Some(parent) = from.parent().map(Path::to_path_buf) else { return };
        let old_name = name_of(&from);
        let select = (target.kind == TargetKind::File).then(|| stem_range(&old_name));
        // The names of the folder are read once, in the background, so each key does no disk work.
        let siblings: Rc<RefCell<HashSet<String>>> = Rc::default();
        let reading = cx.background_spawn({
            let parent = parent.clone();
            async move { child_names(&parent) }
        });
        cx.spawn({
            let siblings = siblings.clone();
            async move |_, _| *siblings.borrow_mut() = reading.await
        })
        .detach();
        let validate: Validate = Rc::new({
            let old_name = old_name.clone();
            move |name| match validate_file_name(name) {
                Err(error) => Some(error.to_string()),
                Ok(()) if name.to_lowercase() == old_name.to_lowercase() => None,
                Ok(()) if siblings.borrow().contains(name) => {
                    Some(format!("Já existe {name} aqui."))
                }
                Ok(()) => None,
            }
        });
        let this = cx.weak_entity();
        let weak = editor.downgrade();
        let on_name: OnName = Box::new(move |name, window, cx| {
            if name == old_name {
                return;
            }
            window
                .spawn(cx, async move |cx| Self::rename_to(this, weak, from, name, cx).await)
                .detach();
        });
        let request = NameRequest {
            place: NamePlace::Rename,
            initial: name_of(&target.path),
            select,
            validate,
            on_name,
        };
        let explorer = editor.read(cx).explorer().clone();
        explorer.update(cx, |explorer, cx| explorer.name_in_tree(&target, request, window, cx));
    }

    async fn rename_to(
        this: WeakEntity<Self>,
        editor: WeakEntity<EditorView>,
        from: PathBuf,
        name: String,
        cx: &mut AsyncWindowContext,
    ) {
        let Some(parent) = from.parent() else { return };
        let to = parent.join(&name);
        let Some(plan) = Self::plan_rename(&this, &editor, &from, &to, cx).await else {
            return;
        };
        let renaming = cx.background_spawn({
            let from = from.clone();
            async move { rename(&from, &name) }
        });
        // Nothing else changes if the disk refused: no tab or path points to a missing file.
        let to = match renaming.await {
            Ok(to) => to,
            Err(error) => {
                cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
                return;
            }
        };
        this.update_in(cx, |this, window, cx| {
            let Some(editor) = editor.upgrade() else { return };
            this.on_renamed(&editor, &from, &to, plan, window, cx);
        })
        .ok();
    }

    /// For a C# file with a type of its name, asks the server for the references and the user
    /// whether to change them. `None` when the user cancels.
    async fn plan_rename(
        this: &WeakEntity<Self>,
        editor: &WeakEntity<EditorView>,
        from: &Path,
        to: &Path,
        cx: &mut AsyncWindowContext,
    ) -> Option<Plan> {
        if from.extension().is_none_or(|extension| extension != "cs") || from.is_dir() {
            return Some(Plan::default());
        }
        // The new name is not a C# identifier, so there is no type to rename to it.
        let new_stem = to.file_stem().unwrap_or_default().to_string_lossy();
        if !is_identifier(&new_stem) {
            return Some(Plan::default());
        }
        let open = editor
            .read_with(cx, |editor, cx| Some(editor.find(from, cx)?.read(cx).text(cx)))
            .ok()
            .flatten();
        let text = match open {
            Some(text) => text.to_string(),
            None => {
                let path = from.to_path_buf();
                cx.background_spawn(async move { read_text(&path) }).await
            }
        };
        if !primary_type_matches(from, &text) {
            return Some(Plan::default());
        }
        let request = this
            .update(cx, |this, cx| {
                let (language, _) = this.language.as_ref()?;
                let language = language.read(cx);
                Some((language.will_rename_files(from, to, &text, cx)?, language.open_texts(cx)))
            })
            .ok()
            .flatten();
        let Some((request, before)) = request else {
            return Some(Plan { edits: None, warn: true });
        };
        let edits = match request.await {
            Ok(edits) => edits,
            Err(_) => return Some(Plan { edits: None, warn: true }),
        };
        if edits.is_empty() {
            return Some(Plan::default());
        }
        let type_name = from.file_stem().map(|stem| stem.to_string_lossy().into_owned());
        // The declaration itself is one of the edits; the rest are the references.
        let references =
            edits.iter().map(|(_, edits)| edits.len()).sum::<usize>().saturating_sub(1);
        match ask_rename_type(&type_name.unwrap_or_default(), references, cx).await? {
            true => Some(Plan { edits: Some((edits, before)), warn: false }),
            false => Some(Plan::default()),
        }
    }

    fn on_renamed(
        &mut self,
        editor: &Entity<EditorView>,
        from: &Path,
        to: &Path,
        plan: Plan,
        window: &mut Window,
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
        if let Some((edits, before)) = plan.edits {
            // The server answered about the old paths; the files are already at the new ones.
            let moved = |path: PathBuf| remap(&path, from, to).unwrap_or(path);
            let edits = edits.into_iter().map(|(path, edits)| (moved(path), edits)).collect();
            let before = before.into_iter().map(|(path, text)| (moved(path), text)).collect();
            self.apply_file_edits(edits, &before, window, cx);
        }
        if plan.warn {
            window.push_notification(Notification::warning(NOT_UPDATED), cx);
        }
        editor.update(cx, |editor, cx| {
            editor.explorer().update(cx, |explorer, cx| {
                explorer.remap_expanded(from, to, cx);
                if let Some(parent) = to.parent() {
                    explorer.reload_dir(parent, cx);
                }
                explorer.reveal(to.to_path_buf(), cx);
            });
        });
        self.schedule_session_save(cx);
    }
}

/// The file's text, or nothing if it cannot be read. Runs on a background thread.
fn read_text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The part before the extension, in bytes, as the dialog selects it: `Pedido` in `Pedido.cs`.
/// Names that start with a dot, as `.editorconfig`, are selected whole.
fn stem_range(name: &str) -> Range<usize> {
    match name.rfind('.') {
        Some(dot) if dot > 0 => 0..dot,
        _ => 0..name.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_stem_is_selected() {
        assert_eq!(stem_range("Pedido.cs"), 0..6);
        assert_eq!(stem_range("Pedido.Testes.cs"), 0..13);
        assert_eq!(stem_range(".editorconfig"), 0..13);
        assert_eq!(stem_range("Modelos"), 0..7);
        assert_eq!(stem_range("Ação.cs"), 0.."Ação".len());
    }
}
