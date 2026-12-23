//! "Anexar ao Processo" (OLARIA-052): the running programs, to debug one of them.

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, ScrollStrategy,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    UniformListScrollHandle, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    uniform_list,
};
use olaria_core::support::processes::{self, Process};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

/// Request to debug a process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attach(pub Process);

pub struct AttachPanel {
    /// Names of the projects of the solution, which come first.
    projects: Vec<String>,
    processes: Vec<Process>,
    is_loading: bool,
    only_dotnet: bool,
    filter: Entity<InputState>,
    /// The chosen process, by its ID.
    selected: Option<i32>,
    scroll: UniformListScrollHandle,
    _filtering: Subscription,
}

impl EventEmitter<Attach> for AttachPanel {}
impl EventEmitter<PanelEvent> for AttachPanel {}

impl AttachPanel {
    pub fn new(projects: Vec<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar processos"));
        let filtering = cx.subscribe(&filter, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                this.keep_selection(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.attach(cx),
            _ => {}
        });
        let mut this = Self {
            projects,
            processes: Vec::new(),
            is_loading: false,
            only_dotnet: true,
            filter,
            selected: None,
            scroll: UniformListScrollHandle::new(),
            _filtering: filtering,
        };
        this.refresh(cx);
        this
    }

    /// Reads the processes again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let projects = self.projects.clone();
        self.is_loading = true;
        cx.spawn(async move |this, cx| {
            let listing = cx.background_spawn(async move {
                let mut found = processes::list();
                processes::sort(&mut found, &projects);
                found
            });
            let found = listing.await;
            this.update(cx, |this, cx| {
                this.processes = found;
                this.is_loading = false;
                this.keep_selection(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn shown(&self, cx: &App) -> Vec<&Process> {
        let filter = self.filter.read(cx).value();
        let kind = |process: &&Process| !self.only_dotnet || process.is_dotnet();
        self.processes.iter().filter(kind).filter(|process| process.matches(&filter)).collect()
    }

    /// The first row takes the place of a selection that is gone.
    fn keep_selection(&mut self, cx: &App) {
        let shown = self.shown(cx);
        let is_there = shown.iter().any(|process| Some(process.id) == self.selected);
        if !is_there {
            let first = shown.iter().find(|process| process.is_mine);
            self.selected = first.map(|process| process.id);
        }
    }

    fn chosen(&self, cx: &App) -> Option<Process> {
        let shown = self.shown(cx);
        let chosen = shown.into_iter().find(|process| Some(process.id) == self.selected);
        chosen.filter(|process| process.is_mine).cloned()
    }

    fn attach(&mut self, cx: &mut Context<Self>) {
        if let Some(process) = self.chosen(cx) {
            cx.emit(Attach(process));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown(cx);
        let last = shown.len().saturating_sub(1);
        let now = shown.iter().position(|process| Some(process.id) == self.selected);
        let next = match (event.keystroke.key.as_str(), now) {
            ("f5", _) if !event.keystroke.modifiers.modified() => {
                cx.stop_propagation();
                return self.refresh(cx);
            }
            ("down", Some(now)) => (now + 1).min(last),
            ("up", Some(now)) => now.saturating_sub(1),
            ("down" | "up", None) => 0,
            _ => return,
        };
        self.selected = shown.get(next).map(|process| process.id);
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.stop_propagation();
        cx.notify();
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .flex_none()
            .px_2()
            .py_1()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div().w(ui(280.)).child(
                    Input::new(&self.filter)
                        .id("process-filter")
                        .small()
                        .prefix(Icon::new(AppIcon::Search).small())
                        .aria_label("Filtrar processos"),
                ),
            )
            .child(
                Checkbox::new("only-dotnet")
                    .label("Mostrar só .NET")
                    .checked(self.only_dotnet)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.only_dotnet = *checked;
                        this.keep_selection(cx);
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("refresh-processes")
                    .ghost()
                    .small()
                    .icon(Icon::new(AppIcon::Refresh))
                    .label("Atualizar")
                    .tooltip("Atualizar a lista (F5)")
                    .disabled(self.is_loading)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                Button::new("attach-process")
                    .primary()
                    .small()
                    .label("Anexar")
                    .tooltip("Depurar o processo escolhido (Enter)")
                    .disabled(self.chosen(cx).is_none())
                    .on_click(cx.listener(|this, _, _, cx| this.attach(cx))),
            )
    }
}

/// A line of the table: the header and the rows share the widths.
fn line(cells: [SharedString; 6], mono: &SharedString) -> gpui_kit::Div {
    let [name, id, title, kind, user, command] = cells;
    let cell =
        |width: f32, text: SharedString| div().w(ui(width)).flex_none().truncate().child(text);
    h_flex()
        .w_full()
        .flex_none()
        .h(ui(24.))
        .px_2()
        .gap_3()
        .child(cell(150., name))
        .child(cell(56., id))
        .child(cell(150., title))
        .child(cell(130., kind))
        .child(cell(90., user))
        .child(div().flex_1().min_w_0().truncate().font_family(mono.clone()).child(command))
}

fn cells(process: &Process) -> [SharedString; 6] {
    let kind = match process.is_dotnet() {
        true => "Gerenciado (.NET)",
        false => "Nativo",
    };
    [
        process.name.clone().into(),
        process.id.to_string().into(),
        process.assembly.clone().unwrap_or_default().into(),
        kind.into(),
        process.user.clone().into(),
        process.command_line().into(),
    ]
}

impl BasePanel for AttachPanel {
    fn panel_name(&self) -> &'static str {
        "attach"
    }
}

impl Panel for AttachPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Anexar ao Processo".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Anexar ao Processo"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for AttachPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.filter.focus_handle(cx)
    }
}

impl Render for AttachPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<Process> = self.shown(cx).into_iter().cloned().collect();
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let (active, hover) = (theme.list_active, theme.list_hover);
        let mono: SharedString = theme.mono_font_family.clone();
        let sans: SharedString = theme.font_family.clone();
        let header = ["Processo", "ID", "Título", "Tipo", "Usuário", "Linha de comando"];
        let empty = rows.is_empty().then_some(match (self.is_loading, self.only_dotnet) {
            (true, _) => "Lendo os processos...",
            (_, true) => "Nenhum programa .NET em execução com este filtro.",
            _ => "Nenhum processo com este filtro.",
        });
        let selected = self.selected;
        let this = cx.entity();
        v_flex()
            .id("attach")
            .size_full()
            .bg(editor_background(cx))
            .capture_key_down(cx.listener(Self::on_key))
            .child(self.render_bar(cx))
            .child(
                line(header.map(SharedString::from), &sans)
                    .font_semibold()
                    .border_b_1()
                    .border_color(border),
            )
            .children(empty.map(|text| div().px_3().py_2().text_color(muted).child(text)))
            .child(
                uniform_list("processes", rows.len(), move |range, _, _| {
                    let rows = rows.get(range).unwrap_or_default().iter();
                    rows.map(|process| {
                        let (this, id, is_mine) = (this.clone(), process.id, process.is_mine);
                        let title = process.assembly.as_ref().unwrap_or(&process.name);
                        line(cells(process), &mono)
                            .id(("process", id.unsigned_abs()))
                            .aria_label(format!("Processo {title}"))
                            .border_b_1()
                            .border_color(border.opacity(0.4))
                            .when(!is_mine, |row| {
                                row.text_color(muted).tooltip(|window, cx| {
                                    let text = "Precisa rodar a Olaria como esse usuário";
                                    Tooltip::new(text).build(window, cx)
                                })
                            })
                            .when(is_mine, |row| row.hover(move |row| row.bg(hover)))
                            .when(selected == Some(id), |row| row.bg(active))
                            .on_click(move |event, _, cx| {
                                this.update(cx, |this, cx| {
                                    this.selected = Some(id);
                                    if event.click_count() == 2 {
                                        this.attach(cx);
                                    }
                                    cx.notify();
                                });
                            })
                            .test_support()
                    })
                    .collect()
                })
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0(),
            )
    }
}
