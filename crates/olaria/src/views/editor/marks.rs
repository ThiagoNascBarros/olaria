//! The Bookmarks window and the Task List in the bottom dock (OLARIA-037). They join the dock
//! the first time they are shown, as in Visual Studio's View menu.

use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, Window,
    component::dock::{DockPlacement, panel_handle},
};

use super::{
    EditorEvent, EditorView,
    bookmarks_panel::{BookmarksEvent, BookmarksPanel},
    task_list::{TaskListPanel, TasksEvent},
};
use crate::integrations::bookmarks::BookmarkStore;

/// The panels and their store, created with the editor.
pub(super) struct Marks {
    pub(super) store: Entity<BookmarkStore>,
    pub(super) bookmarks: Entity<BookmarksPanel>,
    pub(super) tasks: Entity<TaskListPanel>,
    bookmarks_docked: bool,
    tasks_docked: bool,
    _subscriptions: [gpui_kit::Subscription; 3],
}

impl Marks {
    pub(super) fn new(
        root: std::path::PathBuf,
        tokens: Vec<olaria_core::editing::tasks::TaskToken>,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> Self {
        let store = cx.new(|_| BookmarkStore::default());
        let bookmarks = cx.new(|cx| BookmarksPanel::new(store.clone(), root.clone(), cx));
        let tasks = cx.new(|cx| TaskListPanel::new(root, tokens, window, cx));
        let subscriptions = [
            cx.subscribe(&bookmarks, |_, _, event: &BookmarksEvent, cx| {
                cx.emit(EditorEvent::Bookmarks(event.clone()));
            }),
            cx.subscribe(&tasks, |_, _, event: &TasksEvent, cx| {
                cx.emit(EditorEvent::Tasks(event.clone()));
            }),
            // The session keeps the bookmarks, and it is saved when the editor changes.
            cx.observe(&store, |_, _, cx| cx.notify()),
        ];
        Self {
            store,
            bookmarks,
            tasks,
            bookmarks_docked: false,
            tasks_docked: false,
            _subscriptions: subscriptions,
        }
    }
}

impl EditorView {
    pub fn bookmarks(&self) -> &Entity<BookmarkStore> {
        &self.marks.store
    }

    pub fn bookmarks_panel(&self) -> &Entity<BookmarksPanel> {
        &self.marks.bookmarks
    }

    pub fn task_list(&self) -> &Entity<TaskListPanel> {
        &self.marks.tasks
    }

    /// `Ctrl+K, Ctrl+W`: Exibir › Outras Janelas › Indicadores.
    pub fn show_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.marks.bookmarks.clone();
        if !std::mem::replace(&mut self.marks.bookmarks_docked, true) {
            self.dock.update(cx, |dock, cx| {
                dock.add_panel_view(
                    panel_handle(panel.clone()),
                    DockPlacement::Bottom,
                    None,
                    window,
                    cx,
                );
            });
        }
        self.show_panel(&panel, DockPlacement::Bottom, window, cx);
        panel.read(cx).focus_handle(cx).focus(window, cx);
    }

    /// `Ctrl+\, Ctrl+T`: Exibir › Lista de Tarefas.
    pub fn show_task_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.marks.tasks.clone();
        if !std::mem::replace(&mut self.marks.tasks_docked, true) {
            self.dock.update(cx, |dock, cx| {
                dock.add_panel_view(
                    panel_handle(panel.clone()),
                    DockPlacement::Bottom,
                    None,
                    window,
                    cx,
                );
            });
        }
        self.show_panel(&panel, DockPlacement::Bottom, window, cx);
    }
}
