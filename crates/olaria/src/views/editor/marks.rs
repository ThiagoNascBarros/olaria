//! The Bookmarks window, the Task List (OLARIA-037) and "Hierarquia" (OLARIA-042) in the bottom
//! dock. They join the dock
//! the first time they are shown, as in Visual Studio's View menu.

use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, SharedString, Window,
    component::dock::{DockPlacement, panel_handle},
};
use olaria_core::language::{edit_plan::EditPlan, hierarchy::Item};

use super::{
    EditorEvent, EditorView,
    bookmarks_panel::{BookmarksEvent, BookmarksPanel},
    hierarchy::{HierarchyEvent, HierarchyPanel, SiteLines},
    refactor_preview::{RefactorPreview, RefactorPreviewEvent},
    task_list::{TaskListPanel, TasksEvent},
};
use crate::integrations::bookmarks::BookmarkStore;

/// The panels and their store, created with the editor.
pub(super) struct Marks {
    pub(super) store: Entity<BookmarkStore>,
    pub(super) bookmarks: Entity<BookmarksPanel>,
    pub(super) tasks: Entity<TaskListPanel>,
    pub(super) hierarchy: Entity<HierarchyPanel>,
    bookmarks_docked: bool,
    tasks_docked: bool,
    hierarchy_docked: bool,
    refactor: Option<RefactorDock>,
    _subscriptions: [gpui_kit::Subscription; 4],
}

/// "Visualizar alterações", in the dock only while there is something to decide.
struct RefactorDock {
    panel: Entity<RefactorPreview>,
    /// The bottom dock was already open, and stays so.
    was_open: bool,
    _subscription: gpui_kit::Subscription,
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
        let hierarchy = cx.new(|cx| HierarchyPanel::new(root.clone(), cx));
        let tasks = cx.new(|cx| TaskListPanel::new(root, tokens, window, cx));
        let subscriptions = [
            cx.subscribe(&bookmarks, |_, _, event: &BookmarksEvent, cx| {
                cx.emit(EditorEvent::Bookmarks(event.clone()));
            }),
            cx.subscribe(&tasks, |_, _, event: &TasksEvent, cx| {
                cx.emit(EditorEvent::Tasks(event.clone()));
            }),
            cx.subscribe(&hierarchy, |_, _, event: &HierarchyEvent, cx| {
                cx.emit(EditorEvent::Hierarchy(event.clone()));
            }),
            // The session keeps the bookmarks, and it is saved when the editor changes.
            cx.observe(&store, |_, _, cx| cx.notify()),
        ];
        Self {
            store,
            bookmarks,
            tasks,
            hierarchy,
            bookmarks_docked: false,
            tasks_docked: false,
            hierarchy_docked: false,
            refactor: None,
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

    pub fn hierarchy(&self) -> &Entity<HierarchyPanel> {
        &self.marks.hierarchy
    }

    /// Exibir Hierarquia de Chamadas (`Ctrl+K, Ctrl+T`) or de Tipos, from `item`.
    pub fn show_hierarchy(
        &mut self,
        item: Item,
        types: bool,
        lines: SiteLines,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.marks.hierarchy.clone();
        if !std::mem::replace(&mut self.marks.hierarchy_docked, true) {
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
        panel.update(cx, |panel, cx| panel.show(item, types, lines, cx));
        panel.read(cx).focus_handle(cx).focus(window, cx);
    }

    pub fn refactor_preview(&self) -> Option<&Entity<RefactorPreview>> {
        self.marks.refactor.as_ref().map(|dock| &dock.panel)
    }

    /// Shows what a refactoring would change. A new one takes the place of the last.
    pub fn show_refactor_preview(
        &mut self,
        title: impl Into<SharedString>,
        plan: EditPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_refactor_preview(window, cx);
        let solution = self.solution();
        let root = solution.root.clone();
        let projects: Vec<_> = solution
            .projects()
            .into_iter()
            .map(|project| (project.name.clone(), project.dir().to_path_buf()))
            .collect();
        let title = title.into();
        let panel = cx.new(|cx| RefactorPreview::new(root, title, plan, &projects, cx));
        let subscription = cx.subscribe(&panel, |_, _, event: &RefactorPreviewEvent, cx| {
            cx.emit(EditorEvent::RefactorPreview(event.clone()));
        });
        let was_open = self.dock.read(cx).is_dock_open(DockPlacement::Bottom);
        self.dock.update(cx, |dock, cx| {
            let handle = panel_handle(panel.clone());
            dock.add_panel_view(handle, DockPlacement::Bottom, None, window, cx);
        });
        self.show_panel(&panel, DockPlacement::Bottom, window, cx);
        panel.read(cx).focus_handle(cx).focus(window, cx);
        self.marks.refactor = Some(RefactorDock { panel, was_open, _subscription: subscription });
    }

    /// The code gets the focus back.
    pub fn close_refactor_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dock) = self.marks.refactor.take() else { return };
        self.dock.update(cx, |view, cx| {
            view.remove_panel(dock.panel, window, cx);
            if !dock.was_open && view.is_dock_open(DockPlacement::Bottom) {
                view.toggle_dock(DockPlacement::Bottom, window, cx);
            }
        });
        if let Some(active) = self.active() {
            active.read(cx).focus_handle(cx).focus(window, cx);
        }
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
