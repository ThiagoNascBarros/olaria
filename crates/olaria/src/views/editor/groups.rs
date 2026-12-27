//! Tab groups of the editor area: which group is active, where new tabs go, pinning, moving
//! between groups, "Nova Janela" and the commands of a tab's menu.

use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, Window,
    component::Placement,
    component::dock::{DockPlacement, InsertTarget, NodeId, PaneRef, PanelId, panel_handle},
};
use olaria_core::editing::tab_order::{self, CloseScope, TabFlags};

use super::{
    ApiEvent, ApiView, DocumentPanel, EditorEvent, EditorView, ExplorerCommand, Target, TargetKind,
    tab_menu::TabCommand,
    view_panel::{DocumentViewPanel, ViewEvent},
};
use crate::{
    actions::Save,
    views::{
        editorconfig::EditorConfigEvent, launch_profiles::LaunchProfilesEvent,
        project_properties::PropertiesEvent, publish::PublishEvent,
    },
};

/// A tab of the editor area.
#[derive(Clone, PartialEq)]
pub enum DocumentTab {
    Document(Entity<DocumentPanel>),
    View(Entity<DocumentViewPanel>),
}

impl DocumentTab {
    pub fn id(&self) -> PanelId {
        match self {
            Self::Document(panel) => PanelId::from(panel.entity_id()),
            Self::View(view) => PanelId::from(view.entity_id()),
        }
    }

    /// The document the tab shows.
    pub fn document(&self, cx: &App) -> Entity<DocumentPanel> {
        match self {
            Self::Document(panel) => panel.clone(),
            Self::View(view) => view.read(cx).source().clone(),
        }
    }

    fn flags(&self, cx: &App) -> TabFlags {
        match self {
            Self::Document(panel) => {
                let tab = panel.read(cx).tab();
                TabFlags { pinned: tab.pinned, preview: tab.preview }
            }
            Self::View(view) => TabFlags { pinned: view.read(cx).pinned, preview: false },
        }
    }
}

impl EditorView {
    /// The document groups, from left to right and top to bottom.
    pub fn groups(&self, cx: &App) -> Vec<NodeId> {
        let mut groups = Vec::new();
        if let Some(tree) = self.dock.read(cx).layout(DockPlacement::Center) {
            tree.root().walk(&mut |node| {
                if let PaneRef::Tabs { panels, .. } = node.kind()
                    && !panels.is_empty()
                {
                    groups.push(node.id());
                }
            });
        }
        groups
    }

    pub fn group_count(&self, cx: &App) -> usize {
        self.groups(cx).len()
    }

    /// The panels of a group, in tab order.
    pub(super) fn group_panels(&self, node: NodeId, cx: &App) -> Vec<PanelId> {
        let dock = self.dock.read(cx);
        let tree = dock.layout(DockPlacement::Center);
        match tree.and_then(|tree| tree.find_node(node)).map(|node| node.kind()) {
            Some(PaneRef::Tabs { panels, .. }) => panels.to_vec(),
            _ => Vec::new(),
        }
    }

    /// The document tabs of a group, in order.
    pub fn group_tabs(&self, node: NodeId, cx: &App) -> Vec<DocumentTab> {
        self.group_panels(node, cx).into_iter().filter_map(|panel| self.tab_of(panel)).collect()
    }

    pub(super) fn group_of(&self, panel: PanelId, cx: &App) -> Option<NodeId> {
        self.dock.read(cx).layout(DockPlacement::Center)?.find_panel_node(panel)
    }

    /// The group where the next file opens: the one of the tab last used.
    pub fn active_group(&self, cx: &App) -> Option<NodeId> {
        let used = self.recent.iter().find_map(|panel| self.group_of(*panel, cx));
        used.or_else(|| self.groups(cx).first().copied())
    }

    /// The document tab with this panel id, if it is one.
    pub fn tab_of(&self, panel: PanelId) -> Option<DocumentTab> {
        let document =
            self.documents().find(|document| PanelId::from(document.entity_id()) == panel);
        if let Some(document) = document {
            return Some(DocumentTab::Document(document.clone()));
        }
        let view = self.views.iter().find(|(view, _)| PanelId::from(view.entity_id()) == panel);
        view.map(|(view, _)| DocumentTab::View(view.clone()))
    }

    fn flags_of_group(&self, node: NodeId, cx: &App) -> Vec<TabFlags> {
        let flags =
            |panel: PanelId| self.tab_of(panel).map(|tab| tab.flags(cx)).unwrap_or_default();
        self.group_panels(node, cx).into_iter().map(flags).collect()
    }

    /// The tab that receives commands: the last one used.
    pub fn active_tab(&self) -> Option<DocumentTab> {
        self.recent.iter().find_map(|panel| self.tab_of(*panel))
    }

    /// Moves the tab within its group or to another one.
    pub(super) fn move_tab(
        &mut self,
        panel: PanelId,
        node: NodeId,
        ix: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = InsertTarget::Tabs { node, ix, activate: true };
        self.dock.update(cx, |dock, cx| dock.move_panel(panel, target, window, cx));
        cx.notify();
    }

    /// Puts a tab that was just added where Visual Studio puts it in the active group.
    pub(super) fn place_new_tab(
        &mut self,
        panel: PanelId,
        preview: bool,
        group: Option<NodeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = group.filter(|group| self.groups(cx).contains(group)) else { return };
        let mut flags = self.flags_of_group(group, cx);
        // The tab may already be in that group, as the dock puts it in the first one.
        if let Some(ix) = self.group_panels(group, cx).iter().position(|held| *held == panel) {
            flags.remove(ix);
        }
        let ix = match preview {
            true => tab_order::preview_index(&flags),
            false => tab_order::insert_index(&flags, self.tab_settings.get().insert_left),
        };
        self.move_tab(panel, group, Some(ix), window, cx);
    }

    /// Runs a command from a tab, its menu or the "Janela" menu.
    pub fn tab_command(
        &mut self,
        panel: PanelId,
        command: TabCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab_of(panel) else {
            // Another panel of the editor area, like the diff: only closing applies.
            if command == TabCommand::Close {
                self.close_other_panel(panel, window, cx);
            }
            return;
        };
        let document = tab.document(cx);
        let path = document.read(cx).document().path().to_path_buf();
        match command {
            TabCommand::Activate => self.activate_tab(&tab, window, cx),
            TabCommand::Save => {
                self.activate_tab(&tab, window, cx);
                window.dispatch_action(Box::new(Save), cx);
            }
            TabCommand::Close => self.close_tab(&tab, window, cx),
            TabCommand::CloseMany(scope) => self.close_many(panel, scope, window, cx),
            TabCommand::TogglePin => self.toggle_pin(&tab, window, cx),
            TabCommand::CopyFullPath => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
            }
            TabCommand::OpenContainingFolder => {
                let target = Target { kind: TargetKind::File, path, project: None, name: None };
                cx.emit(EditorEvent::ExplorerCommand(ExplorerCommand::OpenInFileManager, target));
            }
            TabCommand::NewGroup { vertical } => {
                let Some(group) = self.group_of(panel, cx) else { return };
                if self.group_panels(group, cx).len() < 2 {
                    return;
                }
                let placement = match vertical {
                    true => Placement::Right,
                    false => Placement::Bottom,
                };
                self.dock.update(cx, |dock, cx| dock.split_at(group, panel, placement, window, cx));
                self.activate_tab(&tab, window, cx);
            }
            TabCommand::MoveToGroup { next } => {
                let groups = self.groups(cx);
                let Some(current) = self
                    .group_of(panel, cx)
                    .and_then(|group| groups.iter().position(|held| *held == group))
                else {
                    return;
                };
                let target = match next {
                    true => groups.get(current + 1),
                    false => current.checked_sub(1).and_then(|ix| groups.get(ix)),
                };
                if let Some(target) = target.copied() {
                    self.move_tab(panel, target, None, window, cx);
                    self.activate_tab(&tab, window, cx);
                }
            }
            TabCommand::NewWindow => {
                let view = self.new_window(&document, window, cx);
                self.activate_tab(&DocumentTab::View(view), window, cx);
            }
            TabCommand::ToggleSplit => {
                document.update(cx, |document, cx| document.toggle_split(window, cx));
                cx.notify();
            }
            TabCommand::Promote => self.promote(&document, cx),
            TabCommand::CompareWithSaved => cx.emit(EditorEvent::CompareWithSaved(document)),
            TabCommand::Git(command) => cx.emit(EditorEvent::DocumentGit(document, command)),
        }
    }

    /// The panel isn't a document: closes it if it can be closed.
    fn close_other_panel(&mut self, panel: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        if self.diff().is_some_and(|diff| PanelId::from(diff.entity_id()) == panel) {
            return self.close_diff(window, cx);
        }
        let is = |id: gpui_kit::EntityId| PanelId::from(id) == panel;
        if self.git_repository().is_some_and(|open| is(open.entity_id())) {
            return self.close_git_repository(window, cx);
        }
        if self.pulls().is_some_and(|open| is(open.entity_id())) {
            return self.close_pulls(window, cx);
        }
        if self.range().is_some_and(|open| is(open.entity_id())) {
            return self.close_range(window, cx);
        }
        if let Some(open) = self.merges().find(|open| is(open.entity_id())).cloned() {
            return open.update(cx, |open, cx| open.request_close(cx));
        }
        if self.git_settings().is_some_and(|open| is(open.entity_id())) {
            return self.close_git_settings(window, cx);
        }
        // Each panel answers for itself: closing in the middle of a change would lose it.
        if let Some(open) = self.packages().filter(|it| is(it.entity_id())).cloned() {
            open.update(cx, |open, cx| open.close(cx));
        } else if let Some(open) = self.solution_packages().filter(|it| is(it.entity_id())).cloned()
        {
            open.update(cx, |open, cx| open.close(cx));
        } else if let Some(open) = self.api_view(ApiView::Objects).cloned()
            && is(open.entity_id())
        {
            open.update(cx, |_, cx| cx.emit(ApiEvent::CloseRequested));
        } else if let Some((open, _)) = self.properties.iter().find(|(it, _)| is(it.entity_id())) {
            open.clone().update(cx, |_, cx| cx.emit(PropertiesEvent::CloseRequested));
        } else if let Some((open, _)) =
            self.launch_profiles.iter().find(|(it, _)| is(it.entity_id()))
        {
            open.clone().update(cx, |_, cx| cx.emit(LaunchProfilesEvent::CloseRequested));
        } else if let Some((open, _)) = self.publishes.iter().find(|(it, _)| is(it.entity_id())) {
            open.clone().update(cx, |_, cx| cx.emit(PublishEvent::CloseRequested));
        } else if let Some((open, _)) = self.editorconfigs.iter().find(|(it, _)| is(it.entity_id()))
        {
            open.clone().update(cx, |_, cx| cx.emit(EditorConfigEvent::CloseRequested));
        }
    }

    pub fn activate_tab(&mut self, tab: &DocumentTab, window: &mut Window, cx: &mut Context<Self>) {
        match tab {
            DocumentTab::Document(panel) => self.activate(panel, window, cx),
            DocumentTab::View(view) => {
                let id = tab.id();
                self.dock.update(cx, |dock, cx| dock.select_panel(id, window, cx));
                view.update(cx, |view, cx| view.focus(window, cx));
                self.set_active_tab(tab.clone(), cx);
            }
        }
    }

    /// Records the tab as the one in use, and its document as the active one.
    pub(super) fn set_active_tab(&mut self, tab: DocumentTab, cx: &mut Context<Self>) {
        tab_order::touch(&mut self.recent, tab.id());
        let document = tab.document(cx);
        self.set_active(document, cx);
    }

    fn close_tab(&mut self, tab: &DocumentTab, window: &mut Window, cx: &mut Context<Self>) {
        match tab {
            DocumentTab::Document(panel) => cx.emit(EditorEvent::CloseRequested(panel.clone())),
            DocumentTab::View(view) => self.remove_view(view, window, cx),
        }
    }

    /// "Fechar todos…": pinned tabs stay. Documents with changes are asked about once.
    fn close_many(
        &mut self,
        panel: PanelId,
        scope: CloseScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = self.group_of(panel, cx) else { return };
        let panels = self.group_panels(group, cx);
        let (tabs, ix): (Vec<_>, usize) = match scope {
            // "Fechar todos os documentos" is every group's.
            CloseScope::All => {
                let all: Vec<_> = self
                    .groups(cx)
                    .into_iter()
                    .flat_map(|group| self.group_panels(group, cx))
                    .collect();
                (all, 0)
            }
            _ => {
                let ix = panels.iter().position(|held| *held == panel).unwrap_or_default();
                (panels, ix)
            }
        };
        let flags: Vec<_> = tabs
            .iter()
            .map(|panel| self.tab_of(*panel).map(|tab| tab.flags(cx)).unwrap_or_default())
            .collect();
        let mut documents = Vec::new();
        for target in tab_order::close_targets(&flags, ix, scope) {
            match self.tab_of(tabs[target]) {
                Some(DocumentTab::Document(document)) => documents.push(document),
                Some(DocumentTab::View(view)) => self.remove_view(&view, window, cx),
                None => self.close_other_panel(tabs[target], window, cx),
            }
        }
        if !documents.is_empty() {
            cx.emit(EditorEvent::CloseMany(documents));
        }
    }

    fn toggle_pin(&mut self, tab: &DocumentTab, window: &mut Window, cx: &mut Context<Self>) {
        let id = tab.id();
        let Some(group) = self.group_of(id, cx) else { return };
        let flags = self.flags_of_group(group, cx);
        let Some(ix) = self.group_panels(group, cx).iter().position(|held| *held == id) else {
            return;
        };
        let target = tab_order::pin_index(&flags, ix);
        match tab {
            DocumentTab::Document(panel) => panel.update(cx, |panel, cx| {
                let mut state = panel.tab();
                state.pinned = !state.pinned;
                // A pinned tab is one the user wants to keep.
                state.preview = false;
                panel.set_tab(state, cx);
            }),
            DocumentTab::View(view) => view.update(cx, |view, cx| {
                view.pinned = !view.pinned;
                cx.notify();
            }),
        }
        self.move_tab(id, group, Some(target), window, cx);
    }

    /// "Nova Janela": another tab of the document, next to it.
    pub fn new_window(
        &mut self,
        document: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DocumentViewPanel> {
        let number = document.update(cx, |document, cx| {
            let mut tab = document.tab();
            tab.views += 1;
            tab.preview = false;
            document.set_tab(tab, cx);
            u8::try_from(tab.views).unwrap_or(u8::MAX)
        });
        self.add_view(document, number, window, cx)
    }

    /// Adds a view tab of the document in the document's group, right after it.
    pub(super) fn add_view(
        &mut self,
        document: &Entity<DocumentPanel>,
        number: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DocumentViewPanel> {
        let view = self.create_view(document, number, window, cx);
        let source = PanelId::from(document.entity_id());
        let group = self.group_of(source, cx);
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(view.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
        });
        if let Some(group) = group {
            let after = self.group_panels(group, cx).iter().position(|held| *held == source);
            let id = PanelId::from(view.entity_id());
            self.move_tab(id, group, after.map(|ix| ix + 1), window, cx);
        }
        view
    }

    /// Makes a "Nova Janela" tab and follows its events, without putting it in a group.
    pub(super) fn create_view(
        &mut self,
        document: &Entity<DocumentPanel>,
        number: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DocumentViewPanel> {
        let view = cx.new(|cx| DocumentViewPanel::new(document.clone(), number, window, cx));
        let subscription = cx.subscribe(&view, |this, view, event: &ViewEvent, cx| match event {
            ViewEvent::Activated => this.set_active_tab(DocumentTab::View(view), cx),
            ViewEvent::Shown if this.active.is_none() => {
                this.set_active_tab(DocumentTab::View(view), cx);
            }
            ViewEvent::Shown => {}
        });
        self.views.push((view.clone(), subscription));
        view
    }

    /// Closes a "Nova Janela" tab. The document stays open.
    pub fn remove_view(
        &mut self,
        view: &Entity<DocumentViewPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.views.retain(|(held, _)| held != view);
        let id = PanelId::from(view.entity_id());
        self.recent.retain(|held| *held != id);
        let source = view.read(cx).source().clone();
        self.renumber_views(&source, cx);
        self.dock.update(cx, |dock, cx| dock.remove_panel(view.clone(), window, cx));
        cx.notify();
    }

    /// After one of a document's tabs closes, the others are numbered 1, 2… again.
    fn renumber_views(&mut self, document: &Entity<DocumentPanel>, cx: &mut Context<Self>) {
        let views = self.views_of(document, cx);
        document.update(cx, |document, cx| {
            let mut tab = document.tab();
            tab.views = views.len() + 1;
            document.set_tab(tab, cx);
        });
    }

    pub(super) fn views_of(
        &self,
        document: &Entity<DocumentPanel>,
        cx: &App,
    ) -> Vec<Entity<DocumentViewPanel>> {
        let views = self.views.iter().map(|(view, _)| view);
        views.filter(|view| view.read(cx).source() == document).cloned().collect()
    }

    /// The preview tab becomes a normal one.
    pub fn promote(&mut self, document: &Entity<DocumentPanel>, cx: &mut Context<Self>) {
        document.update(cx, |document, cx| {
            let mut tab = document.tab();
            if tab.preview {
                tab.preview = false;
                document.set_tab(tab, cx);
            }
        });
        cx.notify();
    }

    /// The preview tab, if one is open.
    pub fn preview(&self, cx: &App) -> Option<Entity<DocumentPanel>> {
        self.documents().find(|document| document.read(cx).is_preview()).cloned()
    }

    /// Next or previous tab of the active group (Ctrl+Alt+PgDn / PgUp).
    pub fn cycle_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else { return };
        let Some(group) = self.group_of(tab.id(), cx) else { return };
        let panels = self.group_panels(group, cx);
        let Some(ix) = panels.iter().position(|held| *held == tab.id()) else { return };
        let next = panels[tab_order::cycle(panels.len(), ix, forward)];
        if let Some(next) = self.tab_of(next) {
            self.activate_tab(&next, window, cx);
        }
    }

    /// Ctrl+Tab: the tab used before the current one, in any group.
    pub fn previous_used_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let previous = self.recent.iter().skip(1).find_map(|panel| self.tab_of(*panel));
        if let Some(previous) = previous {
            self.activate_tab(&previous, window, cx);
        }
    }
}
