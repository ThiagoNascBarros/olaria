//! "Lista de erros" (OLARIA-045): the errors of the build and of the C# server, by scope, origin
//! and text, as in Visual Studio.

mod menu;

use std::{ops::Range, path::PathBuf, rc::Rc};

use gpui_kit::{
    App, AppContext as _, ClickEvent, ClipboardItem, Context, Entity, EventEmitter, FocusHandle,
    Focusable, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement as _, Pixels, Render, ScrollStrategy, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    UniformListScrollHandle, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, Toggle},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    container_query, div,
    prelude::FluentBuilder as _,
    uniform_list,
};
use olaria_core::language::{
    problem::{Problem, Severity},
    problem_set::{Column, Files, Origin, ProblemSet, Scope, Shown, View},
    style_catalog,
};
use serde_json::Value;

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui, ui_px},
    views::columns::{Column as TableColumn, Fit, column_cell, column_title, fit_columns},
};
use menu::OpenMenu;

const ICON_WIDTH: f32 = 20.;
/// Between the columns.
const GAP: f32 = 12.;
/// What the description always has.
const MESSAGE: f32 = 140.;
/// Code, project, file and line.
const COLUMNS: [TableColumn; 4] = [
    TableColumn { leads: true, ..TableColumn::new("problems.code", "Código", 84., 56., 2) },
    TableColumn::new("problems.project", "Projeto", 130., 60., 1),
    TableColumn::new("problems.file", "Arquivo", 200., 80., 3),
    TableColumn::new("problems.line", "Linha", 48., 40., 4),
];

#[derive(Debug, Clone, PartialEq)]
pub enum ProblemsEvent {
    Open(PathBuf, (u32, u32)),
    /// The scope changed: the workspace sends the files it is about.
    Scope,
    /// The menu of this problem opened: what can the server do about it?
    Ask(Problem),
    /// Suprimir › Na Origem or No Arquivo de Supressão, with the action to resolve.
    Suppress(Value),
    SetSeverity(Problem, style_catalog::Severity),
    /// Corrigir todos: the title of the fix and the parameters of the request.
    FixAll(SharedString, Value),
}

pub struct ProblemsPanel {
    root: PathBuf,
    all: ProblemSet,
    view: View,
    files: Files,
    shown: Rc<Shown>,
    selected: Option<usize>,
    search: Entity<InputState>,
    menu: Option<OpenMenu>,
    /// The solution is being analyzed as a whole, not only the open files.
    whole: bool,
    scroll: UniformListScrollHandle,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<ProblemsEvent> for ProblemsPanel {}
impl EventEmitter<PanelEvent> for ProblemsPanel {}

pub fn severity_icon(severity: Severity, cx: &App) -> (AppIcon, Hsla) {
    match severity {
        Severity::Error => (AppIcon::Error, cx.theme().danger),
        Severity::Warning => (AppIcon::Warning, cx.theme().warning),
        Severity::Info => (AppIcon::Info, cx.theme().info),
    }
}

impl ProblemsPanel {
    pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar Lista de Erros"));
        let subscription = cx.subscribe(&search, |this, search, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.view.search = search.read(cx).value().to_string();
                this.filter(cx);
            }
        });
        Self {
            root,
            all: ProblemSet::default(),
            view: View::default(),
            files: Files::default(),
            shown: Rc::default(),
            selected: None,
            search,
            menu: None,
            whole: false,
            scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    pub fn set(&mut self, problems: ProblemSet, whole: bool, cx: &mut Context<Self>) {
        if problems != self.all || whole != self.whole {
            self.all = problems;
            self.whole = whole;
            self.filter(cx);
        }
    }

    /// The files the scopes are about now.
    pub fn set_files(&mut self, files: Files, cx: &mut Context<Self>) {
        if files != self.files {
            self.files = files;
            self.filter(cx);
        }
    }

    pub fn scope(&self) -> Scope {
        self.view.scope
    }

    pub fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.view.scope = scope;
        self.filter(cx);
        cx.emit(ProblemsEvent::Scope);
    }

    pub fn set_origin(&mut self, origin: Origin, cx: &mut Context<Self>) {
        self.view.origin = origin;
        self.filter(cx);
    }

    pub fn sort_by(&mut self, column: Column, cx: &mut Context<Self>) {
        self.view.sort_by(column);
        self.filter(cx);
    }

    pub fn set_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| search.set_value(text.to_owned(), window, cx));
        self.view.search = text.to_owned();
        self.filter(cx);
    }

    /// What the list shows, in order.
    pub fn shown(&self) -> &Shown {
        &self.shown
    }

    /// The codes of every problem, whatever the filters.
    pub fn codes(&self) -> Vec<String> {
        self.all.of(Origin::Both).iter().map(|problem| problem.code.clone()).collect()
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected.and_then(|index| self.shown.rows.get(index)).cloned();
        self.shown = Rc::new(self.all.show(&self.view, &self.files));
        // The selection stays on the same problem while others come and go.
        self.selected =
            selected.and_then(|selected| self.shown.rows.iter().position(|row| *row == selected));
        cx.notify();
    }

    fn open(&self, index: usize, cx: &mut Context<Self>) {
        if let Some(problem) = self.shown.rows.get(index) {
            cx.emit(ProblemsEvent::Open(problem.path.clone(), problem.position));
        }
    }

    fn copy(&self, index: usize, cx: &mut App) {
        if let Some(problem) = self.shown.rows.get(index) {
            cx.write_to_clipboard(ClipboardItem::new_string(problem.copied()));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The search field and the menu have their own keys.
        if !self.focus_handle.is_focused(window) {
            return;
        }
        let count = self.shown.rows.len();
        match (event.keystroke.key.as_str(), event.keystroke.modifiers.control) {
            ("down", _) if count > 0 => {
                self.selected = Some(self.selected.map_or(0, |index| (index + 1).min(count - 1)));
            }
            ("up", _) if count > 0 => {
                self.selected = Some(self.selected.map_or(0, |index| index.saturating_sub(1)));
            }
            ("enter", _) => {
                if let Some(index) = self.selected {
                    self.open(index, cx);
                }
            }
            ("c", true) => {
                if let Some(index) = self.selected {
                    self.copy(index, cx);
                }
            }
            _ => return,
        }
        if let Some(index) = self.selected {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn render_severity(
        &self,
        severity: Severity,
        count: usize,
        [one, many]: [&'static str; 2],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (icon, color) = severity_icon(severity, cx);
        Toggle::new(SharedString::from(one))
            .small()
            .icon(Icon::new(icon).text_color(color))
            .label(format!("{count} {}", if count == 1 { one } else { many }))
            .checked(!self.view.hidden.contains(&severity))
            .on_click(cx.listener(move |this, visible: &bool, _, cx| {
                this.view.hidden.retain(|hidden| *hidden != severity);
                if !visible {
                    this.view.hidden.push(severity);
                }
                this.filter(cx);
            }))
    }

    /// A button with the choice made, and the others in its menu.
    fn render_choice<T: Copy + PartialEq + 'static>(
        id: &'static str,
        name: &str,
        current: T,
        choices: &'static [T],
        label: fn(T) -> &'static str,
        choose: fn(&mut Self, T, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<T> {
        let this = cx.entity().downgrade();
        Button::new(id)
            .small()
            .outline()
            .label(label(current))
            .dropdown_caret(true)
            .accessibility_label(format!("{name}: {}", label(current)))
            .dropdown_menu(move |menu, _, _| {
                choices.iter().fold(menu, |menu, choice| {
                    let (this, choice) = (this.clone(), *choice);
                    menu.item(
                        PopupMenuItem::new(label(choice)).checked(choice == current).on_click(
                            move |_, _, cx| {
                                this.update(cx, |this, cx| choose(this, choice, cx)).ok();
                            },
                        ),
                    )
                })
            })
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = &self.shown;
        h_flex()
            .flex_none()
            .p_2()
            .gap_2()
            .child(Self::render_choice(
                "problems-scope",
                "Escopo",
                self.view.scope,
                &Scope::ALL,
                Scope::label,
                Self::set_scope,
                cx,
            ))
            .child(self.render_severity(Severity::Error, shown.errors, ["erro", "erros"], cx))
            .child(self.render_severity(Severity::Warning, shown.warnings, ["aviso", "avisos"], cx))
            .child(self.render_severity(
                Severity::Info,
                shown.messages,
                ["mensagem", "mensagens"],
                cx,
            ))
            .child(Self::render_choice(
                "problems-origin",
                "Origem",
                self.view.origin,
                &Origin::ALL,
                Origin::label,
                Self::set_origin,
                cx,
            ))
            .child(div().flex_1())
            .child(
                Input::new(&self.search)
                    .small()
                    .flex_shrink(1.)
                    .min_w(ui(90.))
                    .w(ui(240.))
                    .prefix(Icon::new(IconName::Search).small()),
            )
    }

    fn render_table(&self, size: Size<Pixels>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // Without the padding of the rows and the severity.
        let room = size.width - ui_px(24. + ICON_WIDTH + GAP, cx);
        let columns = fit_columns(&COLUMNS, room, GAP, MESSAGE, cx);
        let header = self.render_header(&columns, cx);
        let list = uniform_list(
            "problems",
            self.shown.rows.len(),
            cx.processor(move |this, range: Range<usize>, _, cx| {
                range.map(|index| this.render_row(index, &columns, cx)).collect::<Vec<_>>()
            }),
        );
        v_flex().size_full().child(header).map(|table| match self.shown.rows.is_empty() {
            true => table.child(
                div().px_3().py_2().text_color(cx.theme().muted_foreground).child(self.empty()),
            ),
            false => table.child(list.track_scroll(&self.scroll).flex_1()),
        })
    }

    fn render_header(&self, columns: &Fit<4>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let header = |id: &'static str, label: &'static str, column: Column| {
            let arrow = (self.view.sort == column).then_some(match self.view.descending {
                true => IconName::ChevronDown,
                false => IconName::ChevronUp,
            });
            h_flex()
                .id(id)
                .gap_1()
                .cursor_pointer()
                .aria_label(match column {
                    Column::Severity => "Ordenar por severidade".to_owned(),
                    _ => format!("Ordenar por {}", label.to_lowercase()),
                })
                .child(label)
                .children(arrow.map(|arrow| Icon::new(arrow).xsmall()))
                .on_click(cx.listener(move |this, _, _, cx| this.sort_by(column, cx)))
                .test_support()
        };
        h_flex()
            .flex_none()
            .h(ui(22.))
            .px_3()
            .gap_3()
            .text_color(cx.theme().muted_foreground)
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.5))
            .child(
                div()
                    .w(ui(ICON_WIDTH))
                    .flex_none()
                    // With no name of its own, it needs a place to click.
                    .child(header("problems-by-severity", "!", Column::Severity)),
            )
            .children(columns.widths[0].map(|width| {
                let title = header("problems-by-code", "Código", Column::Code);
                column_title(&COLUMNS[0], width, title, cx)
            }))
            .child(div().flex_1().min_w_0().child(header(
                "problems-by-message",
                "Descrição",
                Column::Message,
            )))
            .children(
                [
                    (1, "problems-by-project", Column::Project),
                    (2, "problems-by-file", Column::File),
                    (3, "problems-by-line", Column::Line),
                ]
                .into_iter()
                .filter_map(|(at, id, column)| {
                    let title = header(id, COLUMNS[at].title, column);
                    Some(column_title(&COLUMNS[at], columns.widths[at]?, title, cx))
                }),
            )
    }

    fn render_code(
        &self,
        index: usize,
        problem: &Problem,
        width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let page = problem.help_url();
        column_cell(width).child(
            div()
                .id(("problem-code", index))
                // Only as wide as its text, so that the rest of the cell selects the row.
                .max_w_full()
                .truncate()
                .child(problem.code.clone())
                .when_some(page, |code, page| {
                    code.text_color(cx.theme().link)
                        .hover(|code| code.underline())
                        .cursor_pointer()
                        .aria_label(format!("Ajuda sobre {}", problem.code))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            cx.open_url(&page);
                        })
                }),
        )
    }

    fn render_row(
        &self,
        index: usize,
        columns: &Fit<4>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let problem = &self.shown.rows[index];
        let (icon, color) = severity_icon(problem.severity, cx);
        let file = problem.path.strip_prefix(&self.root).unwrap_or(&problem.path);
        let file = file.display().to_string();
        let line = problem.position.0 + 1;
        // A multi-line message would break the list's fixed row height.
        let message = problem.message.lines().next().unwrap_or_default().to_owned();
        h_flex()
            .id(("problem", index))
            .w_full()
            .h(ui(24.))
            .px_3()
            .gap_3()
            .hover(|row| row.bg(cx.theme().list_hover))
            .when(self.selected == Some(index), |row| row.bg(cx.theme().list_active))
            .aria_label(format!("{} {message}, {file} linha {line}", problem.code))
            .child(
                div()
                    .w(ui(ICON_WIDTH))
                    .flex_none()
                    .child(Icon::new(icon).small().text_color(color)),
            )
            .children(columns.widths[0].map(|width| self.render_code(index, problem, width, cx)))
            .child(div().flex_1().min_w_0().truncate().child(message))
            .children(
                columns.widths[1].map(|width| {
                    column_cell(width).child(problem.project.clone().unwrap_or_default())
                }),
            )
            .children(columns.widths[2].map(|width| {
                column_cell(width).text_color(cx.theme().muted_foreground).child(file)
            }))
            .children(
                columns.widths[3]
                    .map(|width| column_cell(width).text_right().child(line.to_string())),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.selected = Some(index);
                this.focus_handle.focus(window, cx);
                if event.click_count() == 2 {
                    this.open(index, cx);
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.selected = Some(index);
                    this.open_menu(event.position, window, cx);
                }),
            )
            .test_support()
    }

    fn empty(&self) -> &'static str {
        match self.all.of(self.view.origin).is_empty() {
            false => "Nenhum problema com estes filtros.",
            true if self.whole => "Nenhum problema na solução.",
            true => "Nenhum problema nos arquivos abertos.",
        }
    }
}

impl BasePanel for ProblemsPanel {
    fn panel_name(&self) -> &'static str {
        "problems"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for ProblemsPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        let all = self.all.of(Origin::Both).iter();
        Some(match all.filter(|problem| problem.severity == Severity::Error).count() {
            0 => SharedString::from("Lista de erros"),
            count => format!("Lista de erros ({count})").into(),
        })
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for ProblemsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ProblemsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("problems-panel")
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key))
            .child(self.render_bar(cx))
            .child(div().flex_1().min_h_0().child(container_query(
                cx.processor(|this, size: Size<Pixels>, _, cx| this.render_table(size, cx)),
            )))
            .children(self.render_menu())
    }
}
