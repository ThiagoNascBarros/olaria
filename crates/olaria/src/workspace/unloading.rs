//! Unloaded projects and solution filters (`.slnf`): "Descarregar projeto", "Recarregar
//! projeto", "Descarregar projetos não relacionados" and "Salvar como filtro de solução...".

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use gpui_kit::{AppContext as _, Context, Entity, Window};
use olaria_core::dotnet::{
    dependencies::references::Graph, solution::Solution, solution_filter::SolutionFilter,
};

use super::{Workspace, notify_error};
use crate::views::editor::{EditorView, Target};

/// The project and every project it references, directly or not.
fn related(project: &Path, all: &[PathBuf]) -> BTreeSet<PathBuf> {
    let graph = Graph::read(all);
    let mut keep = BTreeSet::new();
    let mut next = vec![project.to_path_buf()];
    while let Some(current) = next.pop() {
        if keep.insert(current.clone()) {
            next.extend(graph.references(&current).iter().cloned());
        }
    }
    keep
}

fn write_filter(filter: &SolutionFilter) -> Result<(), String> {
    filter.write().map_err(|error| error.to_string())
}

impl Workspace {
    /// Changes which projects are unloaded: the tree, the session, the builds and the C# server
    /// follow.
    pub(super) fn change_unloaded(
        &mut self,
        editor: &Entity<EditorView>,
        change: impl FnOnce(&mut BTreeSet<PathBuf>),
        cx: &mut Context<Self>,
    ) {
        let mut solution: Solution = editor.read(cx).solution().clone();
        let before = solution.unloaded.clone();
        change(&mut solution.unloaded);
        let known: BTreeSet<PathBuf> =
            solution.projects().into_iter().map(|project| project.file.clone()).collect();
        solution.unloaded.retain(|project| known.contains(project));
        if solution.unloaded == before {
            return;
        }
        editor.update(cx, |editor, cx| editor.set_solution(solution, cx));
        self.schedule_session_save(cx);
        self.restart_language_with_config(cx);
    }

    /// "Descarregar projetos não relacionados": keeps the project and what it references.
    pub(super) fn unload_unrelated(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        let all: Vec<PathBuf> = editor
            .read(cx)
            .solution()
            .projects()
            .into_iter()
            .filter(|project| project.exists)
            .map(|project| project.file.clone())
            .collect();
        let project = target.path;
        let reading = cx.background_spawn({
            let all = all.clone();
            async move { related(&project, &all) }
        });
        let editor = editor.clone();
        cx.spawn(async move |this, cx| {
            let keep = reading.await;
            this.update(cx, |this, cx| {
                this.change_unloaded(
                    &editor,
                    |set| {
                        set.clear();
                        set.extend(all.into_iter().filter(|project| !keep.contains(project)));
                    },
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    /// "Salvar como filtro de solução...": the loaded projects, in a `.slnf` next to the solution.
    pub(super) fn save_as_filter(
        &mut self,
        editor: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let solution = editor.read(cx).solution().clone();
        let suggested = format!("{}.slnf", solution.name);
        let picking = cx.prompt_for_new_path(&solution.root, Some(&suggested));
        let editor = editor.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = picking.await else { return };
            this.update_in(cx, |this, window, cx| {
                this.write_filter_to(&editor, with_extension(path), window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Writes the loaded projects of the open solution as the filter `path`.
    pub fn write_filter_to(
        &mut self,
        editor: &Entity<EditorView>,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let solution = editor.read(cx).solution();
        let projects = solution
            .projects()
            .into_iter()
            .filter(|project| solution.is_loaded(&project.file))
            .map(|project| project.file.clone())
            .collect();
        let filter =
            SolutionFilter { path, solution: solution.solution_file().to_path_buf(), projects };
        let writing = cx.background_spawn(async move { write_filter(&filter) });
        cx.spawn_in(window, async move |_, cx| {
            if let Err(error) = writing.await {
                cx.update(|window, cx| notify_error(error, window, cx)).ok();
            }
        })
        .detach();
    }
}

fn with_extension(path: PathBuf) -> PathBuf {
    match path.extension().is_some_and(|extension| extension == "slnf") {
        true => path,
        false => path.with_extension("slnf"),
    }
}
