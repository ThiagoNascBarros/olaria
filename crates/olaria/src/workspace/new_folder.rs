//! "Nova pasta" and "Nova pasta de solução" from the tree.

use std::{path::PathBuf, rc::Rc};

use gpui_kit::{App, AppContext as _, Context, Entity, WeakEntity, Window};
use olaria_core::{
    dotnet::{
        solution::{Solution, SolutionItem},
        solution_edit::add_solution_folder,
    },
    files::{child_names, create_folder, suggest_folder_name_among, validate_file_name},
};

use super::{Workspace, new_item::folder_of, notify_error};
use crate::{
    dialogs::Validate,
    views::editor::{EditorView, NamePlace, NameRequest, OnName, Target, TargetKind},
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
        // Reads the folder once, off the interface thread, before the field opens; the checks
        // while typing then work on that list and never touch the disk.
        let reading = cx.background_spawn({
            let parent = parent.clone();
            async move {
                let names = child_names(&parent);
                (suggest_folder_name_among(&names), names)
            }
        });
        let weak = editor.downgrade();
        let explorer = editor.read(cx).explorer().clone();
        window
            .spawn(cx, async move |cx| {
                let (suggested, names) = reading.await;
                cx.update(|window, cx| {
                    let validate: Validate = Rc::new(move |name| match validate_file_name(name) {
                        Err(error) => Some(error.to_string()),
                        Ok(()) if names.contains(name) => Some(format!("Já existe {name} aqui.")),
                        Ok(()) => None,
                    });
                    let on_name: OnName = Box::new({
                        let parent = parent.clone();
                        move |name, window, cx| {
                            let creating =
                                cx.background_spawn(async move { create_folder(&parent, &name) });
                            window
                                .spawn(cx, async move |cx| {
                                    let result = creating.await;
                                    cx.update(|window, cx| match result {
                                        Ok(path) => reveal_created(&weak, path, cx),
                                        Err(error) => notify_error(error.to_string(), window, cx),
                                    })
                                    .ok();
                                })
                                .detach();
                        }
                    });
                    let request = NameRequest {
                        place: NamePlace::NewChild,
                        initial: suggested,
                        select: None,
                        validate,
                        on_name,
                    };
                    explorer.update(cx, |explorer, cx| {
                        explorer.name_in_tree(&target, request, window, cx)
                    });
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
        // A filter shows the folders of its solution: they are written there.
        let (file, opened) = (solution.solution_file().to_path_buf(), solution.path.clone());
        let weak = editor.downgrade();
        let on_name: OnName = Box::new(move |name, window, cx| {
            let revealed: PathBuf = parent.iter().chain([&name]).collect();
            let saving = cx.background_spawn(async move {
                add_solution_folder(&file, &parent, &name).map_err(|error| error.to_string())?;
                Solution::open(&opened).map_err(|error| error.to_string())
            });
            window
                .spawn(cx, async move |cx| {
                    let result = saving.await;
                    cx.update(|window, cx| match result {
                        Ok(solution) => {
                            weak.update(cx, |editor, cx| {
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
        });
        let request = NameRequest {
            place: NamePlace::NewChild,
            initial: suggested,
            select: None,
            validate,
            on_name,
        };
        let explorer = editor.read(cx).explorer().clone();
        explorer.update(cx, |explorer, cx| explorer.name_in_tree(&target, request, window, cx));
    }
}

/// Reads the folder again and selects the new item in it.
pub(super) fn reveal_created(editor: &WeakEntity<EditorView>, path: PathBuf, cx: &mut App) {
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
