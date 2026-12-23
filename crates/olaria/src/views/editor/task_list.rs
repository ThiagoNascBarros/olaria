//! The Task List (OLARIA-037): the `TODO`, `HACK` and other tokens of the comments of the
//! solution, and the merge conflicts, as in Visual Studio. The tokens are edited in the panel
//! itself until the Options screen exists.

use std::{cmp::Ordering, path::PathBuf, rc::Rc};

use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Render,
    SharedString, Size, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    container_query, div,
    prelude::FluentBuilder as _,
    uniform_list,
};
use olaria_core::editing::tasks::{MERGE_CONFLICT, Priority, TaskItem, TaskToken, validate_token};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui, ui_px},
    views::columns::{Column, Fit, column_cell, column_title, fit_columns},
};

/// Between the columns.
const GAP: f32 = 12.;
/// What the description always has.
const DESCRIPTION: f32 = 140.;
/// Project, file and line.
const COLUMNS: [Column; 3] = [
    Column::new("tasks.project", "Projeto", 140., 60., 1),
    Column::new("tasks.file", "Arquivo", 220., 80., 2),
    Column::new("tasks.line", "Linha", 48., 40., 3),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TasksEvent {
    Open(PathBuf, (u32, u32)),
    /// New tokens: the settings keep them and the solution is scanned again.
    Tokens(Vec<TaskToken>),
    /// The scope changed: the workspace sends what it needs (open files, project).
    Scope,
}

/// Which files the list shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TaskScope {
    CurrentDocument,
    OpenDocuments,
    CurrentProject,
    #[default]
    Solution,
}

impl TaskScope {
    const ALL: [Self; 4] =
        [Self::CurrentDocument, Self::OpenDocuments, Self::CurrentProject, Self::Solution];

    fn label(self) -> &'static str {
        match self {
            Self::CurrentDocument => "Documento atual",
            Self::OpenDocuments => "Documentos abertos",
            Self::CurrentProject => "Projeto atual",
            Self::Solution => "Solução inteira",
        }
    }
}

/// A task with the project its file belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRow {
    pub item: TaskItem,
    pub project: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskColumn {
    Priority,
    Description,
    Project,
    File,
    Line,
}

/// What the scope needs to know: the file of the active tab, the open ones and the folder of
/// the active tab's project.
#[derive(Debug, Clone, Default)]
pub struct ScopeContext {
    pub current: Option<PathBuf>,
    pub open: Vec<PathBuf>,
    pub project_dir: Option<PathBuf>,
}

pub struct TaskListPanel {
    root: PathBuf,
    all: Vec<TaskRow>,
    shown: Rc<Vec<TaskRow>>,
    scope: TaskScope,
    context: ScopeContext,
    sort: (TaskColumn, bool),
    selected: Option<usize>,
    search: Entity<InputState>,
    tokens: Vec<TaskToken>,
    /// The token editor is open, with the name being typed and its priority.
    editing_tokens: Option<(Entity<InputState>, Priority)>,
    token_error: Option<SharedString>,
    scanning: bool,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<TasksEvent> for TaskListPanel {}
impl EventEmitter<PanelEvent> for TaskListPanel {}

fn compare(a: &TaskRow, b: &TaskRow, column: TaskColumn) -> Ordering {
    let place = |row: &TaskRow| (row.item.path.clone(), row.item.line, row.item.column);
    let by = match column {
        // The highest first, as in Visual Studio.
        TaskColumn::Priority => b.item.priority.cmp(&a.item.priority),
        TaskColumn::Description => a.item.text.to_lowercase().cmp(&b.item.text.to_lowercase()),
        TaskColumn::Project => a.project.cmp(&b.project),
        TaskColumn::File => a.item.path.file_name().cmp(&b.item.path.file_name()),
        TaskColumn::Line => a.item.line.cmp(&b.item.line),
    };
    by.then_with(|| place(a).cmp(&place(b)))
}

impl TaskListPanel {
    pub fn new(
        root: PathBuf,
        tokens: Vec<TaskToken>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar Lista de Tarefas"));
        let subscription = cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter(cx);
            }
        });
        Self {
            root,
            all: Vec::new(),
            shown: Rc::default(),
            scope: TaskScope::default(),
            context: ScopeContext::default(),
            sort: (TaskColumn::Priority, false),
            selected: None,
            search,
            tokens,
            editing_tokens: None,
            token_error: None,
            scanning: false,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![subscription],
        }
    }

    pub fn set_tasks(&mut self, rows: Vec<TaskRow>, cx: &mut Context<Self>) {
        self.all = rows;
        self.filter(cx);
    }

    /// Replaces the tasks of one file, after it was edited or saved.
    pub fn set_file_tasks(
        &mut self,
        path: &std::path::Path,
        rows: Vec<TaskRow>,
        cx: &mut Context<Self>,
    ) {
        self.all.retain(|row| row.item.path != path);
        self.all.extend(rows);
        self.filter(cx);
    }

    pub fn set_scanning(&mut self, scanning: bool, cx: &mut Context<Self>) {
        self.scanning = scanning;
        cx.notify();
    }

    pub fn set_tokens(&mut self, tokens: Vec<TaskToken>, cx: &mut Context<Self>) {
        self.tokens = tokens;
        cx.notify();
    }

    pub fn scope(&self) -> TaskScope {
        self.scope
    }

    pub fn set_scope(&mut self, scope: TaskScope, cx: &mut Context<Self>) {
        self.scope = scope;
        self.filter(cx);
        cx.emit(TasksEvent::Scope);
    }

    pub fn set_context(&mut self, context: ScopeContext, cx: &mut Context<Self>) {
        self.context = context;
        if self.scope != TaskScope::Solution {
            self.filter(cx);
        }
    }

    pub fn set_sort(&mut self, column: TaskColumn, cx: &mut Context<Self>) {
        let descending = self.sort.0 == column && !self.sort.1;
        self.sort = (column, descending);
        self.filter(cx);
    }

    pub fn set_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| search.set_value(text.to_owned(), window, cx));
        self.filter(cx);
    }

    /// The rows the list shows, in order.
    pub fn shown(&self) -> &[TaskRow] {
        &self.shown
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let search = self.search.read(cx).value().to_lowercase();
        let in_scope = |row: &TaskRow| {
            let path = &row.item.path;
            match self.scope {
                TaskScope::Solution => true,
                TaskScope::CurrentDocument => self.context.current.as_ref() == Some(path),
                TaskScope::OpenDocuments => self.context.open.contains(path),
                TaskScope::CurrentProject => {
                    self.context.project_dir.as_ref().is_some_and(|dir| path.starts_with(dir))
                }
            }
        };
        let matches = |row: &TaskRow| {
            search.is_empty()
                || row.item.text.to_lowercase().contains(&search)
                || row.item.path.to_string_lossy().to_lowercase().contains(&search)
        };
        let mut shown: Vec<_> =
            self.all.iter().filter(|row| in_scope(row) && matches(row)).cloned().collect();
        let (column, descending) = self.sort;
        shown.sort_by(|a, b| match descending {
            true => compare(b, a, column),
            false => compare(a, b, column),
        });
        self.shown = Rc::new(shown);
        self.selected = self.selected.filter(|index| *index < self.shown.len());
        cx.notify();
    }

    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.shown.get(index) {
            cx.emit(TasksEvent::Open(row.item.path.clone(), (row.item.line, row.item.column)));
        }
    }

    fn copy(&self, index: usize, cx: &mut App) {
        if let Some(row) = self.shown.get(index) {
            cx.write_to_clipboard(ClipboardItem::new_string(row.item.text.clone()));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let count = self.shown.len();
        match (key, event.keystroke.modifiers.control) {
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
        cx.stop_propagation();
        cx.notify();
    }

    /// Opens or closes the token editor.
    pub fn toggle_token_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_tokens.take().is_some() {
            cx.notify();
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Novo token"));
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add_token(window, cx),
                InputEvent::Change => {
                    this.token_error = None;
                    cx.notify();
                }
                _ => {}
            },
        );
        self._subscriptions.push(subscription);
        input.update(cx, |input, cx| input.focus(window, cx));
        self.editing_tokens = Some((input, Priority::Normal));
        cx.notify();
    }

    /// Types a new token and adds it, as the Options page's "Adicionar".
    pub fn add_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, priority)) = &self.editing_tokens else { return };
        let name = input.read(cx).value().trim().to_owned();
        if let Err(error) = validate_token(&name, &self.tokens) {
            self.token_error = Some(error.into());
            cx.notify();
            return;
        }
        let mut tokens = self.tokens.clone();
        tokens.push(TaskToken::new(&name, *priority));
        input.update(cx, |input, cx| input.set_value("", window, cx));
        self.change_tokens(tokens, cx);
    }

    fn change_tokens(&mut self, tokens: Vec<TaskToken>, cx: &mut Context<Self>) {
        self.tokens = tokens.clone();
        cx.emit(TasksEvent::Tokens(tokens));
        cx.notify();
    }

    fn render_tokens(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (input, priority) = self.editing_tokens.as_ref()?;
        let this = cx.entity().downgrade();
        let chips = self.tokens.iter().enumerate().map(|(index, token)| {
            let removable = token.name != MERGE_CONFLICT;
            let name = token.name.clone();
            h_flex()
                .gap_1()
                .px_2()
                .h(ui(22.))
                .rounded(ui(4.))
                .border_1()
                .border_color(cx.theme().border)
                .child(token.name.clone())
                .child(div().text_color(cx.theme().muted_foreground).child(token.priority.label()))
                .when(removable, |chip| {
                    chip.child(
                        Button::new(("remove-token", index))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(AppIcon::Dismiss))
                            .accessibility_label(format!("Remover {name}"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let mut tokens = this.tokens.clone();
                                tokens.retain(|token| token.name != name);
                                this.change_tokens(tokens, cx);
                            })),
                    )
                })
        });
        let current = *priority;
        Some(
            v_flex()
                .flex_none()
                .px_2()
                .py_1()
                .gap_1()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(h_flex().flex_wrap().gap_1().children(chips))
                .child(
                    h_flex()
                        .gap_2()
                        .child(Input::new(input).small().w(ui(180.)))
                        .child(
                            Button::new("token-priority")
                                .small()
                                .outline()
                                .label(format!("Prioridade: {}", current.label()))
                                .dropdown_menu(move |mut menu, _, _| {
                                    for priority in Priority::ALL {
                                        let this = this.clone();
                                        let item = PopupMenuItem::new(priority.label())
                                            .checked(priority == current)
                                            .on_click(move |_, _, cx| {
                                                this.update(cx, |this, cx| {
                                                    if let Some((_, chosen)) =
                                                        &mut this.editing_tokens
                                                    {
                                                        *chosen = priority;
                                                    }
                                                    cx.notify();
                                                })
                                                .ok();
                                            });
                                        menu = menu.item(item);
                                    }
                                    menu
                                }),
                        )
                        .child(
                            Button::new("token-add").small().primary().label("Adicionar").on_click(
                                cx.listener(|this, _, window, cx| this.add_token(window, cx)),
                            ),
                        )
                        .children(
                            self.token_error
                                .clone()
                                .map(|error| div().text_color(cx.theme().danger).child(error)),
                        ),
                ),
        )
    }

    fn render_scope(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.scope;
        let this = cx.entity().downgrade();
        Button::new("task-scope")
            .small()
            .outline()
            .label(current.label())
            .accessibility_label(format!("Escopo: {}", current.label()))
            .dropdown_menu(move |mut menu, _, _| {
                for scope in TaskScope::ALL {
                    let this = this.clone();
                    let item = PopupMenuItem::new(scope.label())
                        .checked(scope == current)
                        .on_click(move |_, _, cx| {
                            this.update(cx, |this, cx| this.set_scope(scope, cx)).ok();
                        });
                    menu = menu.item(item);
                }
                menu
            })
    }

    fn render_table(&self, size: Size<Pixels>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // Without the padding of the rows and the priority.
        let room = size.width - ui_px(24. + 24. + GAP, cx);
        let columns = fit_columns(&COLUMNS, room, GAP, DESCRIPTION, cx);
        let header = self.render_header(&columns, cx);
        let list = uniform_list(
            "tasks",
            self.shown.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range.map(|index| this.render_row(index, &columns, cx)).collect::<Vec<_>>()
            }),
        );
        v_flex().size_full().child(header).map(|table| match self.shown.is_empty() {
            true => {
                table.child(
                    div().px_3().py_2().text_color(cx.theme().muted_foreground).child(
                        "Nenhuma tarefa. Comentários com TODO, HACK ou UNDONE aparecem aqui.",
                    ),
                )
            }
            false => table.child(list.flex_1()),
        })
    }

    fn render_header(&self, columns: &Fit<3>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (sorted, descending) = self.sort;
        let header = |id: &'static str, label: &'static str, column: TaskColumn| {
            let arrow = (sorted == column).then_some(match descending {
                true => IconName::ChevronUp,
                false => IconName::ChevronDown,
            });
            h_flex()
                .id(id)
                .gap_1()
                .cursor_pointer()
                .aria_label(format!("Ordenar por {label}"))
                .child(label)
                .children(arrow.map(|arrow| Icon::new(arrow).xsmall()))
                .on_click(cx.listener(move |this, _, _, cx| this.set_sort(column, cx)))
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
            .child(div().w(ui(24.)).flex_none().child(header(
                "task-sort-priority",
                "!",
                TaskColumn::Priority,
            )))
            .child(div().flex_1().min_w_0().child(header(
                "task-sort-text",
                "Descrição",
                TaskColumn::Description,
            )))
            .children(
                [
                    (0, "task-sort-project", TaskColumn::Project),
                    (1, "task-sort-file", TaskColumn::File),
                    (2, "task-sort-line", TaskColumn::Line),
                ]
                .into_iter()
                .filter_map(|(at, id, column)| {
                    let title = header(id, COLUMNS[at].title, column);
                    Some(column_title(&COLUMNS[at], columns.widths[at]?, title, cx))
                }),
            )
    }

    fn render_row(
        &self,
        index: usize,
        columns: &Fit<3>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let row = &self.shown[index];
        let item = &row.item;
        let file = item.path.strip_prefix(&self.root).unwrap_or(&item.path).display().to_string();
        let line = item.line + 1;
        let selected = self.selected == Some(index);
        let priority = match item.priority {
            Priority::High => {
                Some(Icon::new(AppIcon::Warning).small().text_color(cx.theme().danger))
            }
            Priority::Low => {
                Some(Icon::new(AppIcon::ArrowDown).small().text_color(cx.theme().muted_foreground))
            }
            Priority::Normal => None,
        };
        h_flex()
            .id(("task", index))
            .w_full()
            .h(ui(24.))
            .px_3()
            .gap_3()
            .when(selected, |row| row.bg(cx.theme().list_active))
            .aria_label(format!("{}, {file} linha {line}", item.text))
            .child(div().w(ui(24.)).flex_none().children(priority))
            .child(div().flex_1().min_w_0().truncate().child(item.text.clone()))
            .children(columns.widths[0].map(|width| {
                column_cell(width)
                    .text_color(cx.theme().muted_foreground)
                    .child(row.project.clone().unwrap_or_default())
            }))
            .children(columns.widths[1].map(|width| column_cell(width).child(file)))
            .children(
                columns.widths[2]
                    .map(|width| column_cell(width).text_right().child(line.to_string())),
            )
            .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                this.selected = Some(index);
                this.focus_handle.focus(window, cx);
                if event.click_count() == 2 {
                    this.open(index, cx);
                }
                cx.notify();
            }))
            .test_support()
            .context_menu({
                let this = cx.entity().downgrade();
                move |menu, _, _| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::new("Copiar").on_click(move |_, _, cx| {
                        let text = this.upgrade().and_then(|this| {
                            this.read(cx).shown.get(index).map(|row| row.item.text.clone())
                        });
                        if let Some(text) = text {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                    }))
                }
            })
    }
}

impl BasePanel for TaskListPanel {
    fn panel_name(&self) -> &'static str {
        "task-list"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for TaskListPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Lista de Tarefas".into())
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for TaskListPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TaskListPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = match self.shown.len() {
            1 => "1 item".to_owned(),
            count => format!("{count} itens"),
        };
        let editing = self.editing_tokens.is_some();
        v_flex()
            .id("task-list-panel")
            .key_context("TaskList")
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key))
            .child(
                h_flex()
                    .flex_none()
                    .p_2()
                    .gap_2()
                    .child(self.render_scope(cx))
                    .child(
                        Input::new(&self.search)
                            .small()
                            .flex_shrink(1.)
                            .min_w(ui(90.))
                            .w(ui(260.))
                            .prefix(Icon::new(IconName::Search).small()),
                    )
                    .child(div().text_color(cx.theme().muted_foreground).child(
                        match self.scanning {
                            true => format!("{count}, procurando..."),
                            false => count,
                        },
                    ))
                    .child(div().flex_1())
                    .child(
                        Button::new("task-tokens")
                            .small()
                            .ghost()
                            .icon(Icon::new(AppIcon::DocumentSettings))
                            .label("Tokens")
                            .selected(editing)
                            .tooltip(
                                "Tokens da Lista de Tarefas (Opções › Ambiente › Lista de Tarefas)",
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_token_editor(window, cx)
                            })),
                    ),
            )
            .children(self.render_tokens(cx))
            .child(div().flex_1().min_h_0().child(container_query(
                cx.processor(|this, size: Size<Pixels>, _, cx| this.render_table(size, cx)),
            )))
    }
}
