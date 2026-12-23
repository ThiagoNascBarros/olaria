//! "Exibição de Classes" and "Pesquisador de Objetos" (OLARIA-048): the types of the projects and,
//! in the second, of the libraries they use, with the members of the chosen one. The first is a
//! narrow window of the right dock; the second, a tab with the description beside the members.

mod render;

use std::path::PathBuf;

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent,
    ScrollStrategy, SharedString, Subscription, UniformListScrollHandle, Window,
    component::{
        dock::{BasePanel, DockPlacement, Panel, PanelControl, PanelEvent, panel_handle},
        input::{InputEvent, InputState},
    },
};
use olaria_core::{
    config::window_layout::Side,
    language::{
        api::{ApiMember, ApiType, Place, matches},
        api_tree::{Content, Group, Row, Tree},
    },
};

use super::{EditorEvent, EditorView};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiView {
    Classes,
    Objects,
}

/// "Procurar em" of the Object Browser.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ApiScope {
    #[default]
    Solution,
    Everything,
}

impl ApiScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Solution => "Minha solução",
            Self::Everything => "Todos os componentes",
        }
    }
}

/// Something of a library, for the C# server to find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySymbol {
    /// A project that uses the library.
    pub project: PathBuf,
    /// With the namespace, as in [`ApiType::full_name`].
    pub type_name: String,
    pub member: Option<ApiMember>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApiEvent {
    /// Read these libraries.
    Read(Vec<PathBuf>),
    /// Which groups to show changed.
    ScopeChanged,
    Open(Place),
    OpenLibrary(LibrarySymbol),
    CloseRequested,
}

pub struct ApiBrowser {
    view: ApiView,
    scope: ApiScope,
    tree: Tree,
    /// As shown; made again when the tree changes.
    rows: Vec<Row>,
    selected: Option<String>,
    /// The type whose members show.
    shown: Option<(usize, usize)>,
    members: Vec<ApiMember>,
    member: Option<usize>,
    search: Entity<InputState>,
    focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    member_scroll: UniformListScrollHandle,
    _subscription: Subscription,
}

impl EventEmitter<ApiEvent> for ApiBrowser {}
impl EventEmitter<PanelEvent> for ApiBrowser {}

impl ApiBrowser {
    pub fn new(view: ApiView, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = match view {
            ApiView::Classes => "Pesquisar classes",
            ApiView::Objects => "Pesquisar tipos e membros",
        };
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).clean_on_escape());
        let subscription = cx.subscribe(&search, |this, search, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let query = search.read(cx).value().to_string();
                this.search(&query, cx);
            }
        });
        Self {
            view,
            scope: ApiScope::default(),
            tree: Tree::default(),
            rows: Vec::new(),
            selected: None,
            shown: None,
            members: Vec::new(),
            member: None,
            search,
            focus_handle: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            member_scroll: UniformListScrollHandle::new(),
            _subscription: subscription,
        }
    }

    pub fn scope(&self) -> ApiScope {
        self.scope
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn members(&self) -> &[ApiMember] {
        &self.members
    }

    /// The projects, and the libraries in the scope. What was read of a library stays.
    pub fn set_groups(&mut self, mut groups: Vec<Group>, cx: &mut Context<Self>) {
        let is_first = self.tree.groups.is_empty();
        for group in groups.iter_mut().filter(|it| it.library.is_some()) {
            let known = self.tree.groups.iter_mut().find(|it| it.library == group.library);
            if let Some(known) = known {
                group.content = std::mem::replace(&mut known.content, Content::Unread);
            }
        }
        self.tree.set_groups(groups);
        if is_first && self.tree.groups.len() == 1 {
            self.refresh(cx);
            let ids: Vec<String> = self.rows.iter().map(|row| row.id.clone()).collect();
            ids.iter().for_each(|id| self.tree.set_expanded(id, true));
        }
        self.refresh(cx);
        self.read_for_search(cx);
    }

    /// What was read of these libraries.
    pub fn set_libraries(
        &mut self,
        read: Vec<(PathBuf, Result<Vec<ApiType>, String>)>,
        cx: &mut Context<Self>,
    ) {
        for (library, types) in read {
            let group =
                self.tree.groups.iter_mut().find(|it| it.library.as_ref() == Some(&library));
            if let Some(group) = group {
                group.content = types.map_or_else(Content::Failed, Content::Types);
            }
        }
        self.refresh(cx);
    }

    /// The rows again, with the same one selected.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.rows = self.tree.rows();
        let selected = self.selected.as_ref();
        let row = self.rows.iter().find(|row| Some(&row.id) == selected);
        let (shown, gone) = (row.and_then(|row| row.target), row.is_none());
        if gone {
            self.selected = None;
        }
        self.show_members(shown);
        cx.notify();
    }

    fn show_members(&mut self, of: Option<(usize, usize)>) {
        let kept = self.member.and_then(|at| self.members.get(at)).map(|it| it.label.clone());
        self.shown = of;
        self.members = self.shown_type().map(|it| it.members.clone()).unwrap_or_default();
        self.member = self.members.iter().position(|it| Some(&it.label) == kept.as_ref());
        // A search for a member brings it into sight, among the others of its type.
        let query = self.tree.query();
        let found = |it: &ApiMember| !query.is_empty() && matches(&it.name, query);
        if let Some(at) = self.member.or_else(|| self.members.iter().position(found)) {
            self.member_scroll.scroll_to_item(at, ScrollStrategy::Center);
        }
    }

    fn shown_type(&self) -> Option<&ApiType> {
        let (group, at) = self.shown?;
        self.tree.groups.get(group)?.types().get(at)
    }

    fn search(&mut self, query: &str, cx: &mut Context<Self>) {
        self.tree.set_query(query);
        if query.trim().is_empty()
            && let Some((group, at)) = self.shown
        {
            // What was found stays in sight in the whole tree.
            self.selected = self.tree.reveal(group, at);
        }
        self.refresh(cx);
        if let Some(at) = self.selected_index() {
            self.scroll.scroll_to_item(at, ScrollStrategy::Center);
        }
        self.read_for_search(cx);
    }

    /// The search looks at everything in the scope, so what is missing is read.
    fn read_for_search(&mut self, cx: &mut Context<Self>) {
        if self.tree.query().is_empty() {
            return;
        }
        let unread = self.tree.groups.iter_mut().filter(|it| it.content == Content::Unread);
        let libraries: Vec<PathBuf> = unread
            .filter_map(|it| {
                it.content = Content::Reading;
                it.library.clone()
            })
            .collect();
        if !libraries.is_empty() {
            cx.emit(ApiEvent::Read(libraries));
            cx.notify();
        }
    }

    /// Whether a search still waits for libraries.
    fn is_reading(&self) -> bool {
        self.tree.groups.iter().any(|it| it.content == Content::Reading)
    }

    pub fn set_scope(&mut self, scope: ApiScope, cx: &mut Context<Self>) {
        if self.scope != scope {
            self.scope = scope;
            cx.emit(ApiEvent::ScopeChanged);
            cx.notify();
        }
    }

    fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.rows.iter().position(|row| row.id == *selected)
    }

    pub fn select(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(at) else { return };
        let target = row.target;
        self.selected = Some(row.id.clone());
        self.member = None;
        self.show_members(target);
        self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        cx.notify();
    }

    pub fn toggle(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(at).filter(|row| row.expandable).cloned() else { return };
        self.tree.set_expanded(&row.id, !row.expanded);
        if let Some(group) = self.tree.unread(&row.id)
            && let Some(library) = self.tree.groups[group].library.clone()
        {
            self.tree.groups[group].content = Content::Reading;
            cx.emit(ApiEvent::Read(vec![library]));
        }
        self.refresh(cx);
    }

    /// Goes to the chosen member, or to the type.
    pub fn open(&mut self, member: Option<usize>, cx: &mut Context<Self>) {
        let Some((group, _)) = self.shown else { return };
        let (Some(group), Some(it)) = (self.tree.groups.get(group), self.shown_type()) else {
            return;
        };
        let member = member.and_then(|at| self.members.get(at));
        let event = if group.library.is_some() {
            ApiEvent::OpenLibrary(LibrarySymbol {
                project: group.project.clone(),
                type_name: it.full_name(),
                member: member.cloned(),
            })
        } else {
            let place = match member {
                Some(member) => member.place.as_ref(),
                None => it.places.first(),
            };
            let Some(place) = place else { return };
            ApiEvent::Open(place.clone())
        };
        cx.emit(event);
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let last = self.rows.len().saturating_sub(1);
        let at = self.selected_index();
        let Some(row) = at.and_then(|at| self.rows.get(at)) else {
            if matches!(event.keystroke.key.as_str(), "up" | "down") && !self.rows.is_empty() {
                self.select(0, cx);
                cx.stop_propagation();
            }
            return;
        };
        let at = at.unwrap_or_default();
        match event.keystroke.key.as_str() {
            "up" => self.select(at.saturating_sub(1), cx),
            "down" => self.select((at + 1).min(last), cx),
            "right" if row.expandable && !row.expanded => self.toggle(at, cx),
            "right" => self.select((at + 1).min(last), cx),
            "left" if row.expandable && row.expanded => self.toggle(at, cx),
            "left" => {
                let depth = row.depth;
                let parent = self.rows[..at].iter().rposition(|row| row.depth < depth);
                if let Some(parent) = parent {
                    self.select(parent, cx);
                }
            }
            "enter" => self.open(self.member, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl BasePanel for ApiBrowser {
    fn panel_name(&self) -> &'static str {
        match self.view {
            ApiView::Classes => "class-view",
            ApiView::Objects => "object-browser",
        }
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for ApiBrowser {
    /// The name on the document tab bar, which draws its own tabs.
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.title_text().into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui_kit::IntoElement {
        self.title_text()
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for ApiBrowser {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// The two views, each made the first time it shows.
#[derive(Default)]
pub(super) struct ApiPanels {
    classes: Option<(Entity<ApiBrowser>, Subscription)>,
    objects: Option<(Entity<ApiBrowser>, Subscription)>,
}

impl EditorView {
    pub fn api_view(&self, view: ApiView) -> Option<&Entity<ApiBrowser>> {
        let slot = match view {
            ApiView::Classes => &self.apis.classes,
            ApiView::Objects => &self.apis.objects,
        };
        slot.as_ref().map(|(panel, _)| panel)
    }

    /// `Ctrl+Shift+C` and `Ctrl+Alt+J`.
    pub fn show_api_view(
        &mut self,
        view: ApiView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ApiBrowser> {
        let placement = match view {
            ApiView::Classes => DockPlacement::Right,
            ApiView::Objects => DockPlacement::Center,
        };
        let panel = match self.api_view(view) {
            Some(panel) => panel.clone(),
            None => {
                let panel = cx.new(|cx| ApiBrowser::new(view, window, cx));
                let subscription = cx.subscribe_in(
                    &panel,
                    window,
                    move |this, panel, event: &ApiEvent, window, cx| match event {
                        ApiEvent::CloseRequested => {
                            this.apis.objects = None;
                            let panel = panel.clone();
                            this.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
                        }
                        event => cx.emit(EditorEvent::Api(panel.clone(), event.clone())),
                    },
                );
                let slot = match view {
                    ApiView::Classes => &mut self.apis.classes,
                    ApiView::Objects => &mut self.apis.objects,
                };
                *slot = Some((panel.clone(), subscription));
                match view {
                    ApiView::Classes => {
                        self.add_tool(&panel, "class-view", Side::Right, window, cx);
                    }
                    ApiView::Objects => self.dock.update(cx, |dock, cx| {
                        let handle = panel_handle(panel.clone());
                        dock.add_panel_view(handle, placement, None, window, cx);
                    }),
                }
                panel
            }
        };
        self.show_panel(&panel, placement, window, cx);
        self.focus_tool(&panel, window, cx);
        panel
    }
}
