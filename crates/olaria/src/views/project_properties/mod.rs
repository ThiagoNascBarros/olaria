//! "Propriedades" tab of a project, as the Visual Studio Project Designer: pages and sections on
//! the left, every property in one scrolling list on the right, a search on top. Values are
//! written as soon as they change (text fields when Enter is pressed or the field is left).

mod controls;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        resizable::{h_resizable, resizable_panel},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::dotnet::csproj::{
    CATALOG, Control, Evaluated, Item, Page, PropertySpec, PropertyState, Scope, search_score,
    validate,
};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
    views::arrangement::{pane, remember},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropertiesEvent {
    Set { name: String, scope: Scope, value: String },
    Reset { name: String },
    PerConfiguration { name: String, on: bool },
    AddUsing { include: String, metadata: Vec<(String, String)> },
    RemoveUsing { include: String },
    OpenProjectFile,
    OpenLaunchProfiles,
    CloseRequested,
}

/// A text field: the property and, for a per-configuration row, its configuration.
type FieldKey = (&'static str, Option<usize>);

pub struct ProjectPropertiesPanel {
    project: PathBuf,
    name: SharedString,
    states: Vec<PropertyState>,
    usings: Vec<Item>,
    configurations: Vec<Scope>,
    query: Entity<InputState>,
    new_using: Entity<InputState>,
    fields: HashMap<FieldKey, Entity<InputState>>,
    errors: HashMap<FieldKey, String>,
    selected: (Page, &'static str),
    collapsed: HashSet<Page>,
    scroll: ScrollHandle,
    /// The last values MSBuild gave, kept while the project is read again.
    evaluated: HashMap<String, Evaluated>,
    /// Reading the project and asking MSBuild; replacing it cancels the previous read.
    loading: Option<Task<()>>,
    focus_handle: FocusHandle,
    subscriptions: Vec<Subscription>,
}

impl EventEmitter<PropertiesEvent> for ProjectPropertiesPanel {}
impl EventEmitter<PanelEvent> for ProjectPropertiesPanel {}

impl ProjectPropertiesPanel {
    pub fn new(project: &Path, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query =
            cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar propriedades (Ctrl+E)"));
        let new_using = cx.new(|cx| InputState::new(window, cx).placeholder("Namespace"));
        let searched = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.scroll.set_offset(Default::default());
                cx.notify();
            }
        });
        let added = cx.subscribe(&new_using, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.add_using(cx);
            }
        });
        let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        Self {
            project: project.to_path_buf(),
            name: name.into(),
            states: Vec::new(),
            usings: Vec::new(),
            configurations: Vec::new(),
            query,
            new_using,
            fields: HashMap::new(),
            errors: HashMap::new(),
            selected: (Page::Application, "Geral"),
            collapsed: HashSet::new(),
            scroll: ScrollHandle::new(),
            evaluated: HashMap::new(),
            loading: None,
            focus_handle: cx.focus_handle(),
            subscriptions: vec![searched, added],
        }
    }

    pub fn project(&self) -> &Path {
        &self.project
    }

    pub fn states(&self) -> &[PropertyState] {
        &self.states
    }

    pub fn configurations(&self) -> &[Scope] {
        &self.configurations
    }

    pub fn evaluated(&self) -> &HashMap<String, Evaluated> {
        &self.evaluated
    }

    pub fn set_evaluated(&mut self, evaluated: HashMap<String, Evaluated>) {
        self.evaluated = evaluated;
    }

    pub fn set_loading(&mut self, task: Task<()>) {
        self.loading = Some(task);
    }

    /// Shows what the project file says now. Fields being edited keep what is typed.
    pub fn set_states(
        &mut self,
        states: Vec<PropertyState>,
        usings: Vec<Item>,
        configurations: Vec<Scope>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for state in &states {
            if !is_text(state.spec.control) {
                continue;
            }
            let mut keys = vec![((state.spec.name, None), state.value.clone())];
            for (index, (_, value)) in state.per_config.iter().enumerate() {
                keys.push(((state.spec.name, Some(index)), value.clone()));
            }
            for (key, value) in keys {
                let field = self.field(key, state.spec, window, cx);
                let editing = field.read(cx).focus_handle(cx).is_focused(window);
                if !editing && field.read(cx).value() != value.as_str() {
                    field.update(cx, |field, cx| field.set_value(value, window, cx));
                }
                self.errors.remove(&key);
            }
        }
        self.states = states;
        self.usings = usings;
        self.configurations = configurations;
        cx.notify();
    }

    fn field(
        &mut self,
        key: FieldKey,
        _: &'static PropertySpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(field) = self.fields.get(&key) {
            return field.clone();
        }
        let field = cx.new(|cx| InputState::new(window, cx));
        let subscription = cx.subscribe(&field, move |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.commit(key, cx);
            }
        });
        self.subscriptions.push(subscription);
        self.fields.insert(key, field.clone());
        field
    }

    /// Validates a text field and writes it when it changed.
    fn commit(&mut self, key: FieldKey, cx: &mut Context<Self>) {
        let Some(field) = self.fields.get(&key) else { return };
        let value = field.read(cx).value().to_string();
        let Some(state) = self.states.iter().find(|s| s.spec.name == key.0) else { return };
        let (scope, current) = match key.1 {
            Some(index) => match state.per_config.get(index) {
                Some((scope, current)) => (scope.clone(), current.clone()),
                None => return,
            },
            None => (Scope::All, state.value.clone()),
        };
        if let Err(message) = validate(key.0, &value) {
            self.errors.insert(key, message);
            return cx.notify();
        }
        self.errors.remove(&key);
        if value != current || (key.1.is_none() && !state.local && !value.is_empty()) {
            cx.emit(PropertiesEvent::Set { name: key.0.to_owned(), scope, value });
        }
        cx.notify();
    }

    fn add_using(&mut self, cx: &mut Context<Self>) {
        let include = self.new_using.read(cx).value().trim().to_owned();
        if include.is_empty() {
            return;
        }
        if let Err(message) = validate("RootNamespace", &include) {
            self.errors.insert(("Using", None), message);
            return cx.notify();
        }
        self.errors.remove(&("Using", None));
        cx.emit(PropertiesEvent::AddUsing { include, metadata: Vec::new() });
    }

    /// The properties the search lets through, in catalog order.
    fn visible(&self, cx: &App) -> Vec<&PropertyState> {
        let query = self.query.read(cx).value().to_string();
        self.states.iter().filter(|state| search_score(state.spec, &query).is_some()).collect()
    }

    fn select(&mut self, page: Page, section: &'static str, cx: &mut Context<Self>) {
        self.selected = (page, section);
        let visible = self.visible(cx);
        // The list holds a heading before each section, then its properties.
        let mut index = 0;
        let mut last = None;
        for state in visible {
            let here = (state.spec.page, state.spec.section);
            if last != Some(here) {
                if here == (page, section) {
                    break;
                }
                index += 1;
                last = Some(here);
            }
            index += 1;
        }
        self.scroll.scroll_to_top_of_item(index);
        cx.notify();
    }

    fn render_nav(&self, visible: &[&PropertyState], cx: &mut Context<Self>) -> impl IntoElement {
        let mut items: Vec<AnyElement> = Vec::new();
        for page in Page::ALL {
            let sections: Vec<&'static str> = {
                let mut sections = Vec::new();
                for state in visible.iter().filter(|s| s.spec.page == page) {
                    if !sections.contains(&state.spec.section) {
                        sections.push(state.spec.section);
                    }
                }
                sections
            };
            if sections.is_empty() {
                continue;
            }
            let open = !self.collapsed.contains(&page);
            let toggle = cx.listener(
                move |this: &mut Self,
                      _: &gpui_kit::ClickEvent,
                      _: &mut Window,
                      cx: &mut Context<Self>| {
                    if !this.collapsed.remove(&page) {
                        this.collapsed.insert(page);
                    }
                    cx.notify();
                },
            );
            let chevron = if open { IconName::ChevronDown } else { IconName::ChevronRight };
            items.push(
                h_flex()
                    .id(SharedString::from(format!("page-row:{}", page.label())))
                    .w_full()
                    .h(ui(26.))
                    .pl_1()
                    .gap_0p5()
                    .rounded(ui(4.))
                    .hover(|row| row.bg(cx.theme().accent))
                    .child(Icon::new(chevron).xsmall().text_color(cx.theme().muted_foreground))
                    .child(
                        Button::new(SharedString::from(format!("page:{}", page.label())))
                            .ghost()
                            .small()
                            .font_semibold()
                            .label(page.label())
                            .accessibility_label(page.label())
                            .on_click(toggle),
                    )
                    .into_any_element(),
            );
            for section in sections.into_iter().filter(|_| open) {
                let selected = self.selected == (page, section);
                let label = format!("{} › {section}", page.label());
                items.push(
                    h_flex()
                        .id(SharedString::from(format!("section:{label}")))
                        .w_full()
                        .h(ui(26.))
                        .pl(ui(30.))
                        .rounded(ui(4.))
                        .cursor_pointer()
                        .when(selected, |row| {
                            row.bg(cx.theme().accent).border_l_2().border_color(cx.theme().primary)
                        })
                        .hover(|row| row.bg(cx.theme().accent))
                        .on_click(cx.listener(move |this, _, _, cx| this.select(page, section, cx)))
                        .child(
                            Button::new(SharedString::from(format!("go:{label}")))
                                .ghost()
                                .small()
                                .label(section)
                                .accessibility_label(label.clone())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select(page, section, cx)
                                })),
                        )
                        .into_any_element(),
                );
            }
        }
        v_flex()
            .id("properties-nav")
            .size_full()
            .p_1p5()
            .gap_0p5()
            .border_r_1()
            .border_color(cx.theme().border)
            .overflow_y_scroll()
            .children(items)
    }

    fn render_list(
        &self,
        visible: &[&PropertyState],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let query = self.query.read(cx).value().to_string();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut last = None;
        for state in visible {
            let here = (state.spec.page, state.spec.section);
            if last != Some(here) {
                last = Some(here);
                rows.push(controls::heading(state.spec.page, state.spec.section, cx));
            }
            rows.push(self.render_property(state, &query, window, cx));
        }
        if visible.is_empty() {
            rows.push(
                div()
                    .py_4()
                    .text_color(cx.theme().muted_foreground)
                    .child("Nenhuma propriedade encontrada.")
                    .into_any_element(),
            );
        } else if !query.trim().is_empty() {
            let pages: HashSet<Page> = visible.iter().map(|s| s.spec.page).collect();
            let count = visible.len();
            let text = format!(
                "{count} {} em {} {}.",
                if count == 1 { "propriedade encontrada" } else { "propriedades encontradas" },
                pages.len(),
                if pages.len() == 1 { "página" } else { "páginas" }
            );
            rows.push(
                div().pt_4().text_color(cx.theme().muted_foreground).child(text).into_any_element(),
            );
        }
        v_flex()
            .id("properties-list")
            .flex_1()
            .min_w_0()
            .h_full()
            .px_6()
            .pb_6()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows)
    }
}

pub(crate) fn is_text(control: Control) -> bool {
    matches!(
        control,
        Control::Text
            | Control::File
            | Control::Folder
            | Control::EditableChoice(_)
            | Control::BuildEvent
    )
}

/// Every property of the catalog with no value: what the tab shows before the project is read.
pub fn empty_states() -> Vec<PropertyState> {
    CATALOG
        .iter()
        .map(|spec| PropertyState {
            spec,
            value: String::new(),
            local: false,
            origin: None,
            per_config: Vec::new(),
            locked: None,
        })
        .collect()
}

impl BasePanel for ProjectPropertiesPanel {
    fn panel_name(&self) -> &'static str {
        "project-properties"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for ProjectPropertiesPanel {
    /// The name on the document tab bar, which draws its own tabs.
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.name.clone())
    }

    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.name.clone();
        h_flex()
            .gap_1p5()
            .child(
                Icon::new(AppIcon::DocumentSettings).size(ui(14.)).text_color(cx.theme().success),
            )
            .child(name.clone())
            .child(
                div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                    Button::new("close")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                        .accessibility_label(format!("Fechar propriedades de {name}"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(PropertiesEvent::CloseRequested);
                        })),
                ),
            )
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for ProjectPropertiesPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ProjectPropertiesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visible: Vec<PropertyState> = self.visible(cx).into_iter().cloned().collect();
        let visible: Vec<&PropertyState> = visible.iter().collect();
        let searching = !self.query.read(cx).value().trim().is_empty();
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(
                div().flex_none().p_3().border_b_1().border_color(cx.theme().border).child(
                    div().max_w(ui(520.)).child(
                        Input::new(&self.query)
                            .id("properties-query")
                            .aria_label("Pesquisar propriedades")
                            .prefix(Icon::new(IconName::Search).small())
                            .when(searching, |input| input.cleanable(true)),
                    ),
                ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("properties-panes")
                        .child(
                            pane("properties.nav", 200., 120.0..400., cx)
                                .child(self.render_nav(&visible, cx)),
                        )
                        .child(resizable_panel().child(self.render_list(&visible, window, cx)))
                        .on_resize(remember([Some("properties.nav"), None])),
                ),
            )
    }
}
