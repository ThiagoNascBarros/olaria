//! "Nova pasta" and "Nova pasta de solução" from the tree.

use std::{path::PathBuf, rc::Rc};

use gpui_kit::{AppContext as _, Context, Entity, Window, component::WindowExt as _};
use olaria_core::{
    dotnet::{
        solution::{Solution, SolutionItem},
        solution_edit::add_solution_folder,
    },
    files::{create_folder, suggest_folder_name, validate_file_name},
};

use super::{Workspace, new_item::folder_of, notify_error};
use crate::{
    dialogs::{Validate, ask_name},
    views::editor::{EditorView, Target, TargetKind},
};

impl Workspace {
    /// Creates a folder on disk, inside the project or folder clicked.
    pub(super) fn new_folder(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = folder_of(&target) else { return };
        if window.has_active_dialog(cx) {
            return;
        }
        let suggested = suggest_folder_name(&parent);
        let validate: Validate = Rc::new({
            let parent = parent.clone();
            move |name| match validate_file_name(name) {
                Err(error) => Some(error.to_string()),
                Ok(()) if parent.join(name).exists() => Some(format!("Já existe {name} aqui.")),
                Ok(()) => None,
            }
        });
        let editor = editor.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let Some(name) = ask_name("Nova pasta", "Criar", suggested, None, validate, cx).await
            else {
                return;
            };
            let creating = cx.background_spawn(async move { create_folder(&parent, &name) });
            let result = creating.await;
            this.update_in(cx, |_, window, cx| match result {
                Ok(path) => {
                    editor
                        .update(cx, |editor, cx| {
                            editor.explorer().update(cx, |explorer, cx| {
                                if let Some(parent) = path.parent() {
                                    explorer.reload_dir(parent, cx);
                                }
                                explorer.reveal(path, cx);
                            });
                        })
                        .ok();
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Adds a folder to the solution file, at its top or inside the solution folder clicked.
    pub(super) fn new_solution_folder(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let parent: Vec<String> = match target.kind {
            TargetKind::Solution => Vec::new(),
            TargetKind::SolutionFolder => target
                .path
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect(),
            _ => return,
        };
        let solution = editor.read(cx).solution().clone();
        let siblings = folder_names(&solution.items, &parent);
        let suggested = (1..)
            .map(|number| format!("NovaPasta{number}"))
            .find(|name| !siblings.iter().any(|sibling| sibling.eq_ignore_ascii_case(name)))
            .unwrap_or_default();
        let validate: Validate = Rc::new(move |name| match validate_file_name(name) {
            Err(error) => Some(error.to_string()),
            Ok(()) if siblings.iter().any(|sibling| sibling.eq_ignore_ascii_case(name)) => {
                Some(format!("Já existe a pasta de solução {name} aqui."))
            }
            Ok(()) => None,
        });
        let file = solution.path.clone();
        let editor = editor.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let title = "Nova pasta de solução";
            let Some(name) = ask_name(title, "Criar", suggested, None, validate, cx).await else {
                return;
            };
            let revealed: PathBuf = parent.iter().chain([&name]).collect();
            let saving = cx.background_spawn(async move {
                add_solution_folder(&file, &parent, &name).map_err(|error| error.to_string())?;
                Solution::open(&file).map_err(|error| error.to_string())
            });
            let result = saving.await;
            this.update_in(cx, |_, window, cx| match result {
                Ok(solution) => {
                    editor
                        .update(cx, |editor, cx| {
                            editor.set_solution(solution, cx);
                            editor.explorer().update(cx, |explorer, cx| {
                                explorer.reveal(revealed, cx);
                            });
                        })
                        .ok();
                }
                Err(error) => notify_error(error, window, cx),
            })
            .ok();
        })
        .detach();
    }
}

/// Names of the solution folders directly inside the folder `parent` (the top, when empty).
fn folder_names(items: &[SolutionItem], parent: &[String]) -> Vec<String> {
    let folders = items.iter().filter_map(|item| match item {
        SolutionItem::Folder { name, items } => Some((name, items)),
        SolutionItem::Project(_) => None,
    });
    match parent.split_first() {
        None => folders.map(|(name, _)| name.clone()).collect(),
        Some((first, rest)) => folders
            .filter(|(name, _)| name.eq_ignore_ascii_case(first))
            .flat_map(|(_, items)| folder_names(items, rest))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str, items: Vec<SolutionItem>) -> SolutionItem {
        SolutionItem::Folder { name: name.into(), items }
    }

    #[test]
    fn folder_names_follow_the_parent_path() {
        let items = vec![folder("Fontes", vec![folder("Testes", vec![])]), folder("Docs", vec![])];
        assert_eq!(folder_names(&items, &[]), ["Fontes", "Docs"]);
        assert_eq!(folder_names(&items, &["Fontes".into()]), ["Testes"]);
        assert!(folder_names(&items, &["Nada".into()]).is_empty());
    }
}
