//! Bookmarks and the Task List (OLARIA-037): the commands, going to a bookmark, and scanning
//! the solution for tasks in the background.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui_kit::{Context, Div, Entity, Stateful, Task, Window, prelude::*};
use olaria_core::{
    dotnet::solution::Solution,
    editing::{
        bookmarks::Direction,
        search,
        tasks::{self, TaskItem},
    },
};

use super::Workspace;
use crate::{
    actions::{
        ClearBookmarks, NextBookmark, NextBookmarkInFolder, PreviousBookmark,
        PreviousBookmarkInFolder, ShowBookmarks, ShowTaskList, ToggleBookmark,
    },
    views::editor::{BookmarksEvent, DocumentPanel, ScopeContext, TaskRow, TasksEvent},
};

/// Files are scanned in batches of this many, so the list grows while the scan goes on.
const BATCH: usize = 200;
/// Typing waits this long before the file's tasks are found again.
const RESCAN_DELAY: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct TaskScan {
    solution: Option<Task<()>>,
    files: HashMap<PathBuf, Task<()>>,
}

/// The project whose folder holds the file, the deepest one.
pub(super) fn project_of(solution: &Solution, path: &Path) -> Option<String> {
    let projects =
        solution.projects().into_iter().filter(|project| path.starts_with(project.dir()));
    let project = projects.max_by_key(|project| project.dir().components().count())?;
    Some(project.name.clone())
}

fn rows(solution: &Solution, items: Vec<TaskItem>) -> Vec<TaskRow> {
    let project = |item: &TaskItem| project_of(solution, &item.path);
    items.into_iter().map(|item| TaskRow { project: project(&item), item }).collect()
}

impl Workspace {
    fn cursor_place(&self, cx: &gpui_kit::App) -> Option<(Entity<DocumentPanel>, PathBuf, u32)> {
        let active = self.editor()?.read(cx).active()?.clone();
        let line = active.read(cx).cursor(cx).0.checked_sub(1)?;
        let path = active.read(cx).document().path().to_path_buf();
        Some((active, path, line))
    }

    /// `Ctrl+K, Ctrl+K`.
    fn toggle_bookmark(&mut self, cx: &mut Context<Self>) {
        let (Some((panel, path, line)), Some(editor)) = (self.cursor_place(cx), self.editor())
        else {
            return;
        };
        let text = panel.read(cx).text(cx).to_string();
        let store = editor.read(cx).bookmarks().clone();
        store.update(cx, |store, cx| store.toggle(&path, line, &text, cx));
    }

    /// `Ctrl+K, Ctrl+N` and the others: opens the file of the next bookmark, if needed.
    fn step_bookmark(
        &mut self,
        next: bool,
        in_folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let store = editor.read(cx).bookmarks().clone();
        // From the selected row of the window when nothing is open.
        let here = self.cursor_place(cx).map(|(_, path, line)| (path, line));
        let here = here.unwrap_or_else(|| (PathBuf::new(), 0));
        let direction = if next { Direction::Next } else { Direction::Previous };
        let Some((path, line)) = store.read(cx).step(&here.0, here.1, direction, in_folder) else {
            return;
        };
        self.open_file(&editor, path, Some((line, 0)), window, cx);
    }

    /// `Ctrl+K, Ctrl+L`, after asking.
    fn clear_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let store = editor.read(cx).bookmarks().clone();
        if store.read(cx).bookmarks().is_empty() {
            return;
        }
        cx.spawn_in(window, async move |_, cx| {
            if crate::dialogs::confirm_clear_bookmarks(cx).await {
                store.update(cx, |store, cx| store.change(cx, |bookmarks| bookmarks.clear()));
            }
        })
        .detach();
    }

    pub(super) fn on_bookmarks_event(
        &mut self,
        event: &BookmarksEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        match event {
            BookmarksEvent::Open(path, line) => {
                self.open_file(&editor, path.clone(), Some((*line, 0)), window, cx);
            }
            BookmarksEvent::Step { next, in_folder } => {
                self.step_bookmark(*next, *in_folder, window, cx);
            }
        }
    }

    pub(super) fn on_tasks_event(
        &mut self,
        event: &TasksEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        match event {
            TasksEvent::Open(path, position) => {
                self.open_file(&editor, path.clone(), Some(*position), window, cx);
            }
            TasksEvent::Tokens(tokens) => {
                let tokens = tokens.clone();
                self.change_settings(|settings| settings.task_tokens = tokens, window, cx);
                self.scan_tasks(cx);
            }
            TasksEvent::Scope => self.update_task_scope(cx),
        }
    }

    /// What "Documento atual", "Documentos abertos" and "Projeto atual" need.
    pub(super) fn update_task_scope(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let editor = editor.read(cx);
        let current = editor.active().map(|panel| panel.read(cx).document().path().to_path_buf());
        let open = editor.documents().map(|panel| panel.read(cx).document().path().to_path_buf());
        let project_dir = current.as_ref().and_then(|path| {
            let projects = editor
                .solution()
                .projects()
                .into_iter()
                .filter(|project| path.starts_with(project.dir()));
            let project = projects.max_by_key(|project| project.dir().components().count())?;
            Some(project.dir().to_path_buf())
        });
        let context = ScopeContext { current, open: open.collect(), project_dir };
        let panel = editor.task_list().clone();
        panel.update(cx, |panel, cx| panel.set_context(context, cx));
    }

    /// Scans the whole solution in the background, in batches; open tabs give their unsaved text.
    pub(super) fn scan_tasks(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let solution = editor.read(cx).solution().clone();
        let roots = search::roots(&solution);
        let unsaved = editor.read(cx).unsaved_texts(cx);
        let tokens = self.settings.task_tokens.clone();
        let panel = editor.read(cx).task_list().clone();
        panel.update(cx, |panel, cx| panel.set_scanning(true, cx));
        self.task_scan.files.clear();
        let (sender, receiver) = async_channel::unbounded::<Vec<TaskItem>>();
        let scanning = cx.background_spawn(async move {
            let files = search::list_files(&roots);
            for batch in files.chunks(BATCH) {
                let items = batch.iter().flat_map(|path| match unsaved.get(path) {
                    Some(text) => tasks::scan(path, text, &tokens),
                    None => tasks::scan_file(path, &tokens),
                });
                if sender.send_blocking(items.collect()).is_err() {
                    return;
                }
            }
        });
        self.task_scan.solution = Some(cx.spawn(async move |_, cx| {
            let _scanning = scanning;
            let mut found = Vec::new();
            while let Ok(batch) = receiver.recv().await {
                found.extend(batch);
                let shown = rows(&solution, found.clone());
                panel.update(cx, |panel, cx| panel.set_tasks(shown, cx));
            }
            panel.update(cx, |panel, cx| panel.set_scanning(false, cx));
        }));
        self.update_task_scope(cx);
    }

    /// After an edit, the file's tasks with the text being typed, without scanning the solution.
    pub(super) fn rescan_tasks_of(
        &mut self,
        panel: &Entity<DocumentPanel>,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let path = panel.read(cx).document().path().to_path_buf();
        let solution = editor.read(cx).solution().clone();
        let list = editor.read(cx).task_list().clone();
        let tokens = self.settings.task_tokens.clone();
        let timer = cx.background_executor().timer(RESCAN_DELAY);
        let panel = panel.downgrade();
        let task = cx.spawn({
            let path = path.clone();
            async move |_, cx| {
                timer.await;
                let Ok(text) = panel.read_with(cx, |panel, cx| panel.text(cx).to_string()) else {
                    return;
                };
                let file = path.clone();
                let items =
                    cx.background_spawn(async move { tasks::scan(&file, &text, &tokens) }).await;
                let shown = rows(&solution, items);
                list.update(cx, |list, cx| list.set_file_tasks(&path, shown, cx));
            }
        });
        self.task_scan.files.insert(path, task);
    }

    pub(super) fn mark_actions(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        root.on_action(cx.listener(|this, _: &ToggleBookmark, _, cx| this.toggle_bookmark(cx)))
            .on_action(cx.listener(|this, _: &NextBookmark, window, cx| {
                this.step_bookmark(true, false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousBookmark, window, cx| {
                this.step_bookmark(false, false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextBookmarkInFolder, window, cx| {
                this.step_bookmark(true, true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousBookmarkInFolder, window, cx| {
                this.step_bookmark(false, true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearBookmarks, window, cx| {
                this.clear_bookmarks(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowBookmarks, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.show_bookmarks(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ShowTaskList, window, cx| {
                this.update_task_scope(cx);
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.show_task_list(window, cx));
                }
            }))
    }
}
