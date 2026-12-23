//! The designer of `.editorconfig` (OLARIA-044), as in Visual Studio: a tab with the preferences by
//! page, each with its value and severity. A change writes its line of the file right away.

use std::{ops::Range, path::PathBuf};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    UniformListScrollHandle, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    uniform_list,
};
use olaria_core::language::style_catalog::{
    CATALOG, Change, Page, Preference, Rule, Severity, naming_rules, rule_change, rules_for,
    severity_of,
};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorConfigEvent {
    /// The panel only changes when the file is written and shown again.
    Write(Change),
    Undo(Change),
    OpenAsText,
    CloseRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignerTab {
    Whitespace,
    CodeStyle,
    Naming,
    Analyzers,
}

impl DesignerTab {
    const ALL: [Self; 4] = [Self::Whitespace, Self::CodeStyle, Self::Naming, Self::Analyzers];

    fn label(self) -> &'static str {
        match self {
            Self::Whitespace => "Espaço em branco",
            Self::CodeStyle => "Estilo de código",
            Self::Naming => "Convenções de nomenclatura",
            Self::Analyzers => "Analisadores",
        }
    }

    fn page(self) -> Option<Page> {
        match self {
            Self::Whitespace => Some(Page::Whitespace),
            Self::CodeStyle => Some(Page::CodeStyle),
            Self::Naming | Self::Analyzers => None,
        }
    }
}

pub struct EditorConfigPanel {
    path: PathBuf,
    text: String,
    tab: DesignerTab,
    /// The preference whose code shows below.
    selected: Option<&'static Preference>,
    sdk: Vec<Rule>,
    /// The rules that the search lets through.
    rules: Vec<Rule>,
    query: Entity<InputState>,
    undo: Vec<Change>,
    scroll: ScrollHandle,
    rule_scroll: UniformListScrollHandle,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<EditorConfigEvent> for EditorConfigPanel {}
impl EventEmitter<PanelEvent> for EditorConfigPanel {}

impl EditorConfigPanel {
    pub fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar regras"));
        let subscription = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter(cx);
            }
        });
        Self {
            path,
            text: String::new(),
            tab: DesignerTab::CodeStyle,
            selected: None,
            sdk: Vec::new(),
            rules: Vec::new(),
            query,
            undo: Vec::new(),
            scroll: ScrollHandle::new(),
            rule_scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.text = text;
        self.filter(cx);
    }

    /// The rules of the installed SDK.
    pub fn set_rules(&mut self, rules: Vec<Rule>, cx: &mut Context<Self>) {
        self.sdk = rules;
        self.filter(cx);
    }

    /// The file was written; `undo` takes the change back, unless it was an undo itself.
    pub fn written(&mut self, text: String, undo: Option<Change>, cx: &mut Context<Self>) {
        self.undo.extend(undo);
        self.set_text(text, cx);
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).value().trim().to_lowercase();
        self.rules = rules_for(&self.text, &self.sdk);
        self.rules.retain(|rule| {
            rule.id.to_lowercase().contains(&query) || rule.title.to_lowercase().contains(&query)
        });
        cx.notify();
    }

    pub fn show_tab(&mut self, tab: DesignerTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.selected = None;
        self.scroll.set_offset(Default::default());
        cx.notify();
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tabs = DesignerTab::ALL.map(|tab| {
            Button::new(tab.label())
                .ghost()
                .small()
                .label(tab.label())
                .selected(self.tab == tab)
                .on_click(cx.listener(move |this, _, _, cx| this.show_tab(tab, cx)))
        });
        h_flex()
            .flex_none()
            .p_2()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(tabs)
            .child(div().flex_1())
            .child(
                Button::new("desfazer-estilo")
                    .ghost()
                    .small()
                    .icon(Icon::new(AppIcon::Undo).small())
                    .label("Desfazer")
                    .accessibility_label("Desfazer a última mudança no .editorconfig")
                    .disabled(self.undo.is_empty())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(change) = this.undo.pop() {
                            cx.emit(EditorConfigEvent::Undo(change));
                        }
                    })),
            )
            .child(
                Button::new("editar-como-texto")
                    .outline()
                    .small()
                    .label("Editar como texto")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(EditorConfigEvent::OpenAsText))),
            )
    }

    fn render_preferences(&self, page: Page, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut group = "";
        for preference in CATALOG.iter().filter(|it| it.page == page) {
            if preference.group != group {
                group = preference.group.as_str();
                rows.push(
                    div()
                        .pt_4()
                        .pb_1()
                        .px_2()
                        .font_semibold()
                        .text_size(ui(14.))
                        .child(group)
                        .into_any_element(),
                );
            }
            rows.push(self.render_preference(preference, cx).into_any_element());
        }
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .id("preferencias")
                    .size_full()
                    .px_3()
                    .pb_4()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
            .vertical_scrollbar(&self.scroll)
    }

    fn render_preference(
        &self,
        preference: &'static Preference,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let setting = preference.read(&self.text);
        let selected = self.selected.is_some_and(|it| it.key == preference.key);
        let value = preference.choice(&setting.value);
        let shown = match value {
            Some(choice) => choice.label.clone(),
            None if setting.value.is_empty() => "O do arquivo".to_owned(),
            None => setting.value.clone(),
        };
        // Groups repeat titles, such as "Em métodos".
        let name = format!("{}: {}", preference.group, preference.title);
        let this = cx.entity();
        let text = self.text.clone();
        let values = Button::new(SharedString::from(format!("valor-{}", preference.key)))
            .outline()
            .small()
            .w(ui(210.))
            .justify_between()
            .label(shown)
            .accessibility_label(name.clone())
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for choice in &preference.choices {
                    let change = preference.value_change(&text, &choice.value);
                    let current = choice.value.eq_ignore_ascii_case(&setting.value);
                    menu = menu.item(item(&choice.label, current, &this, preference, change));
                }
                menu
            });
        let this = cx.entity();
        let text = self.text.clone();
        let severities = setting.severity.map(|current| {
            Button::new(SharedString::from(format!("severidade-{}", preference.key)))
                .outline()
                .small()
                .w(ui(200.))
                .justify_between()
                .label(current.label())
                .accessibility_label(format!("Severidade de {name}"))
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for severity in Severity::ALL {
                        let change = preference.severity_change(&text, severity);
                        let current = severity == current;
                        menu =
                            menu.item(item(severity.label(), current, &this, preference, change));
                    }
                    menu
                })
        });
        h_flex()
            .id(SharedString::from(format!("preferencia-{}", preference.key)))
            .w_full()
            .min_h(ui(34.))
            .px_2()
            .gap_2()
            .rounded(ui(4.))
            .when(selected, |row| row.bg(cx.theme().accent))
            .hover(|row| row.bg(cx.theme().accent))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(preference);
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(setting.written, |title| title.font_semibold())
                    .child(preference.title.as_str()),
            )
            .child(values)
            .children(severities)
    }

    /// The code of every choice of the selected preference, the one in use first in color.
    fn render_example(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let preference = self.selected?;
        let value = preference.read(&self.text).value;
        let muted = cx.theme().muted_foreground;
        let examples: Vec<_> = preference
            .choices
            .iter()
            .filter(|choice| !choice.example.is_empty())
            .map(|choice| {
                let current = choice.value.eq_ignore_ascii_case(&value);
                let title = match current {
                    true => format!("// {} (em uso)", choice.label),
                    false => format!("// {}", choice.label),
                };
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .when(!current, |column| column.text_color(muted))
                    .child(div().text_color(muted).child(title))
                    .children(choice.example.lines().map(|line| {
                        // An empty line needs something to have a height.
                        div().whitespace_nowrap().child(if line.is_empty() { " " } else { line })
                    }))
            })
            .collect();
        (!examples.is_empty()).then(|| {
            h_flex()
                .id("exemplo")
                .flex_none()
                .items_start()
                .gap_4()
                .p_3()
                .border_t_1()
                .border_color(cx.theme().border)
                .text_size(cx.theme().mono_font_size)
                .font_family(cx.theme().mono_font_family.clone())
                .children(examples)
        })
    }

    fn render_naming(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let rules = naming_rules(&self.text);
        let note = match rules.is_empty() {
            true => "Este arquivo não tem convenções de nomenclatura. Elas são escritas no texto.",
            false => "Para mudar uma convenção, use \"Editar como texto\".",
        };
        let cell = |text: &str| div().flex_1().min_w_0().truncate().child(text.to_owned());
        let rows = rules.iter().map(|rule| {
            h_flex()
                .w_full()
                .min_h(ui(30.))
                .gap_3()
                .child(cell(&rule.name).font_semibold())
                .child(cell(&rule.symbols))
                .child(cell(&rule.style))
                .child(cell(rule.severity.map_or("", Severity::label)))
        });
        v_flex()
            .id("convencoes")
            .flex_1()
            .min_h_0()
            .p_4()
            .overflow_y_scroll()
            .child(div().pb_2().text_color(muted).child(note))
            .when(!rules.is_empty(), |list| {
                let titles = ["Convenção", "Símbolos", "Estilo", "Severidade"];
                list.child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .text_xs()
                        .text_color(muted)
                        .children(titles.map(cell)),
                )
            })
            .children(rows)
    }

    fn render_rules(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let none = self.rules.is_empty().then(|| {
            div().p_4().text_color(cx.theme().muted_foreground).child("Nenhuma regra encontrada.")
        });
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                div().p_3().child(
                    div().max_w(ui(520.)).child(
                        Input::new(&self.query)
                            .id("pesquisar-regras")
                            .aria_label("Pesquisar regras")
                            .small()
                            .prefix(Icon::new(AppIcon::Search).xsmall()),
                    ),
                ),
            )
            .children(none)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .child(
                        uniform_list(
                            "regras",
                            self.rules.len(),
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                range.filter_map(|at| this.render_rule(at, cx)).collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.rule_scroll)
                        .size_full(),
                    )
                    .vertical_scrollbar(&self.rule_scroll),
            )
    }

    fn render_rule(&self, at: usize, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let rule = self.rules.get(at)?.clone();
        let current = severity_of(&self.text, &rule.id);
        let this = cx.entity();
        let id = rule.id.clone();
        let severities = Button::new(SharedString::from(format!("regra-{id}")))
            .outline()
            .small()
            .w(ui(200.))
            .justify_between()
            .label(current.map_or("Padrão", Severity::label))
            .accessibility_label(format!("Severidade de {id}"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                let choices = [None].into_iter().chain(Severity::ALL.map(Some));
                for severity in choices {
                    let (this, change) = (this.clone(), rule_change(&id, severity));
                    let item = PopupMenuItem::new(severity.map_or("Padrão", Severity::label))
                        .checked(severity == current)
                        .on_click(move |_, _, cx| {
                            let change = change.clone();
                            this.update(cx, |_, cx| cx.emit(EditorConfigEvent::Write(change)));
                        });
                    menu = menu.item(item);
                }
                menu
            });
        Some(
            h_flex()
                .id(("regra", at))
                .w_full()
                .h(ui(34.))
                .px_2()
                .gap_3()
                .rounded(ui(4.))
                .hover(|row| row.bg(cx.theme().accent))
                .aria_label(format!("{}: {}", rule.id, rule.title))
                .test_support()
                .child(
                    div()
                        .w(ui(76.))
                        .flex_none()
                        .font_family(cx.theme().mono_font_family.clone())
                        .when(current.is_some(), |id| id.font_semibold())
                        .child(rule.id),
                )
                .child(div().flex_1().min_w_0().truncate().child(rule.title))
                .child(severities),
        )
    }
}

/// A choice of a preference, which also shows its code.
fn item(
    label: &'static str,
    current: bool,
    panel: &Entity<EditorConfigPanel>,
    preference: &'static Preference,
    change: Change,
) -> PopupMenuItem {
    let panel = panel.clone();
    PopupMenuItem::new(label).checked(current).on_click(move |_, _, cx| {
        let change = change.clone();
        panel.update(cx, |this, cx| {
            this.selected = Some(preference);
            cx.emit(EditorConfigEvent::Write(change));
        });
    })
}

impl BasePanel for EditorConfigPanel {
    fn panel_name(&self) -> &'static str {
        "editorconfig"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for EditorConfigPanel {
    /// The name on the document tab bar, which draws its own tabs.
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(".editorconfig".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        ".editorconfig"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for EditorConfigPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for EditorConfigPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.tab {
            DesignerTab::Naming => self.render_naming(cx).into_any_element(),
            DesignerTab::Analyzers => self.render_rules(cx).into_any_element(),
            tab => {
                let page = tab.page().unwrap_or(Page::CodeStyle);
                self.render_preferences(page, cx).into_any_element()
            }
        };
        let example = self.render_example(cx);
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(self.render_header(cx))
            .child(page)
            .children(example)
    }
}
