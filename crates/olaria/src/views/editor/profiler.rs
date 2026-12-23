//! "Criador de Perfil de Desempenho" (OLARIA-055): records where the time of a program goes and
//! shows the report.

use std::{collections::HashSet, path::PathBuf, time::Instant};

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        dock::{DockPlacement, PanelEvent, panel_handle},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::{
    diagnostics::{
        counters::Counters,
        cpu_profile::{Call, CpuProfile, Function},
    },
    support::processes::{self, Process},
};

use super::{
    EditorEvent, EditorView,
    diagnostics::{counter_rows, tools_notice},
    table::{cell, line, tab_panel, wide_cell},
};
use crate::{
    assets::AppIcon,
    integrations::diagnostics::{Diagnostics, Tools},
    theme::{editor_background, ui},
};

/// How many functions the first list shows, and the smallest share of the time that matters.
const MAX_FUNCTIONS: usize = 15;
const MIN_SHARE: f64 = 0.1;

/// What to measure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    /// `None`: the startup project, which is started for it.
    pub process: Option<Process>,
    pub cpu: bool,
    pub counters: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfilerEvent {
    Start(Recording),
    Stop,
    /// The code of a function of the report.
    ShowCode(String),
}

/// What the panel is doing.
#[derive(Default)]
pub enum Stage {
    /// Choosing what to measure.
    #[default]
    Choosing,
    /// Building and starting the program.
    Starting,
    Recording(Instant),
    /// The recording ended and is being read.
    Reading,
    /// The profile and its file. `None`: only the counters were read.
    Report(Option<(CpuProfile, PathBuf)>),
}

pub struct ProfilerPanel {
    diagnostics: Entity<Diagnostics>,
    stage: Stage,
    recording: Recording,
    counters: Counters,
    problem: Option<SharedString>,
    /// The calls shown open, by the position of each one above it.
    open: HashSet<Vec<usize>>,
    focus: FocusHandle,
    _watching: Subscription,
}

impl EventEmitter<ProfilerEvent> for ProfilerPanel {}
impl EventEmitter<PanelEvent> for ProfilerPanel {}

impl ProfilerPanel {
    pub fn new(diagnostics: Entity<Diagnostics>, cx: &mut Context<Self>) -> Self {
        let watching = cx.observe(&diagnostics, |_, _, cx| cx.notify());
        Self {
            diagnostics,
            stage: Stage::Choosing,
            recording: Recording { process: None, cpu: true, counters: false },
            counters: Counters::default(),
            problem: None,
            open: HashSet::new(),
            focus: cx.focus_handle(),
            _watching: watching,
        }
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    pub fn set_stage(&mut self, stage: Stage, cx: &mut Context<Self>) {
        match &stage {
            Stage::Report(report) => {
                self.open.clear();
                if let Some((profile, _)) = report {
                    open_hot(&profile.calls, &mut Vec::new(), &mut self.open);
                }
            }
            Stage::Starting => {
                self.counters = Counters::default();
                self.problem = None;
            }
            _ => {}
        }
        self.stage = stage;
        cx.notify();
    }

    /// Back to the options, saying what went wrong.
    pub fn fail(&mut self, problem: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.stage = Stage::Choosing;
        self.problem = Some(problem.into());
        cx.notify();
    }

    pub fn read_counters(&mut self, text: &str, cx: &mut Context<Self>) {
        self.counters.read(text);
        cx.notify();
    }

    fn render_options(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        let is_ready = *self.diagnostics.read(cx).tools() == Tools::Ready;
        let (danger, muted) = (cx.theme().danger, cx.theme().muted_foreground);
        let this = cx.entity();
        let target = match &self.recording.process {
            Some(process) => process_name(process),
            None => "Projeto de inicialização".into(),
        };
        let chosen = self.recording.process.as_ref().map(|process| process.id);
        let targets = Button::new("profile-target")
            .small()
            .outline()
            .label(target)
            .accessibility_label("Alvo")
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                // Read now: programs start and end all the time.
                let mut found = processes::list();
                processes::sort(&mut found, &[]);
                found.retain(|process| process.is_dotnet() && process.is_mine);
                for option in std::iter::once(None).chain(found.into_iter().map(Some)) {
                    let this = this.clone();
                    let label = match &option {
                        Some(process) => process_name(process),
                        None => "Projeto de inicialização".into(),
                    };
                    let is_chosen = option.as_ref().map(|process| process.id) == chosen;
                    let item = PopupMenuItem::new(label).checked(is_chosen);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            this.recording.process = option.clone();
                            cx.notify();
                        });
                    }));
                }
                menu
            });
        let can_start = is_ready && (self.recording.cpu || self.recording.counters);
        v_flex()
            .px_4()
            .py_3()
            .gap_3()
            .child(div().font_semibold().child("O que medir"))
            .child(
                Checkbox::new("profile-cpu")
                    .label("Uso da CPU")
                    .checked(self.recording.cpu)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.recording.cpu = *checked;
                        cx.notify();
                    })),
            )
            .child(
                Checkbox::new("profile-counters")
                    .label("Contadores .NET")
                    .checked(self.recording.counters)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.recording.counters = *checked;
                        cx.notify();
                    })),
            )
            .child(h_flex().gap_2().child("Alvo").child(targets))
            .child(div().text_color(muted).child(
                "O programa roda sem o depurador. Em Release, os tempos são os de produção.",
            ))
            .children(self.problem.clone().map(|text| div().text_color(danger).child(text)))
            .child(
                h_flex().child(
                    Button::new("start-profile")
                        .small()
                        .primary()
                        .label("Iniciar")
                        .accessibility_label("Iniciar coleta")
                        .disabled(!can_start)
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.emit(ProfilerEvent::Start(this.recording.clone()));
                        })),
                ),
            )
    }

    fn render_recording(&self, since: Instant, cx: &mut Context<Self>) -> gpui_kit::Div {
        let seconds = since.elapsed().as_secs();
        v_flex()
            .py_3()
            .gap_3()
            .child(
                h_flex()
                    .px_4()
                    .gap_3()
                    .child(Icon::new(AppIcon::Record).text_color(cx.theme().danger))
                    .child(format!("Coletando há {seconds} s"))
                    .child(
                        Button::new("stop-profile")
                            .small()
                            .primary()
                            .label("Parar coleta")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ProfilerEvent::Stop))),
                    ),
            )
            .child(counter_rows(self.counters.rows()))
    }

    fn render_report(
        &self,
        profile: &CpuProfile,
        path: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let (border, muted) = (cx.theme().border, cx.theme().muted_foreground);
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let title = |name: &'static str| {
            row_cells(name.into(), "Próprio".into(), "Total".into())
                .font_semibold()
                .border_y_1()
                .border_color(border)
        };
        let is_empty = profile.functions.is_empty();
        let functions: Vec<_> = profile
            .functions
            .iter()
            .take(MAX_FUNCTIONS)
            .take_while(|function| profile.share(function.own) >= MIN_SHARE)
            .enumerate()
            .map(|(index, function)| {
                let label = format!("Função {}", function.name);
                let row = row_cells(
                    function.name.clone().into(),
                    percent(profile.share(function.own)),
                    percent(profile.share(function.total)),
                );
                self.row(("function", index), label, row, function, cx)
            })
            .collect();
        let mut calls = Vec::new();
        self.render_calls(&profile.calls, &mut Vec::new(), profile, &mut calls, cx);
        let counters = self.counters.rows();
        let total = format!("{:.1} s de CPU", profile.total / 1000.).replace('.', ",");
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .child(div().font_semibold().child(total))
                    .child(div().flex_1().text_color(muted).child(file))
                    .child(new_recording(cx)),
            )
            .children(is_empty.then(|| {
                let text = "O programa não usou a CPU durante a coleta.";
                div().px_3().text_color(muted).child(text)
            }))
            .when(!is_empty, |report| {
                report.child(
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .child(title("Funções principais"))
                        .children(functions)
                        .child(div().h_3())
                        .child(title("Árvore de chamadas"))
                        .children(calls)
                        .when(!counters.is_empty(), |report| {
                            report
                                .child(div().h_3())
                                .child(line(24.).px_3().font_semibold().child("Contadores .NET"))
                                .child(counter_rows(counters))
                        }),
                )
            })
    }

    /// The counters, when nothing else was measured.
    fn render_counted(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        let title = div().flex_1().font_semibold().child("Contadores .NET");
        v_flex()
            .child(h_flex().px_3().py_2().gap_3().child(title).child(new_recording(cx)))
            .child(counter_rows(self.counters.rows()))
    }

    /// The lines of the tree, only the ones that are open.
    fn render_calls(
        &self,
        calls: &[Call],
        above: &mut Vec<usize>,
        profile: &CpuProfile,
        rows: &mut Vec<gpui_kit::AnyElement>,
        cx: &mut Context<Self>,
    ) {
        for (index, call) in calls.iter().enumerate() {
            above.push(index);
            let is_open = self.open.contains(above);
            let (place, clay) = (above.clone(), cx.theme().primary);
            let arrow = if is_open { IconName::ChevronDown } else { IconName::ChevronRight };
            let function = &call.function;
            let toggle = Button::new(("toggle-call", rows.len()))
                .ghost()
                .xsmall()
                .icon(Icon::new(arrow))
                .accessibility_label(format!("Abrir ou fechar {}", function.name))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.open.remove(&place) {
                        this.open.insert(place.clone());
                    }
                    cx.notify();
                }));
            let depth = above.len() - 1;
            let name = h_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .pl(ui(depth as f32 * 14.))
                .child(match call.children.is_empty() {
                    true => div().w(ui(20.)).into_any_element(),
                    false => toggle.into_any_element(),
                })
                .when(call.is_hot, |name| {
                    name.child(Icon::new(AppIcon::Fire).xsmall().text_color(clay))
                })
                .child(div().min_w_0().truncate().child(function.name.clone()));
            let row = line(24.)
                .px_3()
                .child(name)
                .child(cell(80., percent(profile.share(function.own))))
                .child(cell(80., percent(profile.share(function.total))))
                .when(call.is_hot, |row| row.bg(clay.opacity(0.08)));
            let mark = if call.is_hot { ", caminho crítico" } else { "" };
            let label = format!("Chamada {}{mark}", function.name);
            rows.push(self.row(("call", rows.len()), label, row, function, cx).into_any_element());
            if is_open {
                self.render_calls(&call.children, above, profile, rows, cx);
            }
            above.pop();
        }
    }

    /// A line of the report: a double click shows the code.
    fn row(
        &self,
        id: (&'static str, usize),
        label: String,
        row: gpui_kit::Div,
        function: &Function,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (name, hover) = (function.name.clone(), cx.theme().list_hover);
        row.id(id)
            .aria_label(label)
            .hover(move |row| row.bg(hover))
            .on_click(cx.listener(move |_, event: &gpui_kit::ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    cx.emit(ProfilerEvent::ShowCode(name.clone()));
                }
            }))
            .test_support()
    }
}

fn new_recording(cx: &mut Context<ProfilerPanel>) -> Button {
    let again = cx.listener(|this: &mut ProfilerPanel, _, _, cx| {
        this.set_stage(Stage::Choosing, cx);
    });
    Button::new("new-profile").small().outline().label("Nova coleta").on_click(again)
}

/// Opens the calls on the critical path, so that it shows whole.
fn open_hot(calls: &[Call], above: &mut Vec<usize>, open: &mut HashSet<Vec<usize>>) {
    if let Some((index, call)) = calls.iter().enumerate().find(|(_, call)| call.is_hot) {
        above.push(index);
        open.insert(above.clone());
        open_hot(&call.children, above, open);
    }
}

fn process_name(process: &Process) -> SharedString {
    format!("[{}] {}", process.id, process.assembly.as_ref().unwrap_or(&process.name)).into()
}

fn percent(share: f64) -> SharedString {
    format!("{share:.1} %").replace('.', ",").into()
}

fn row_cells(name: SharedString, own: SharedString, total: SharedString) -> gpui_kit::Div {
    line(24.).px_3().child(wide_cell(name)).child(cell(80., own)).child(cell(80., total))
}

tab_panel!(ProfilerPanel, "profiler", "Criador de Perfil");

impl Focusable for ProfilerPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ProfilerPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let waiting = |text: &'static str| div().px_4().py_3().text_color(muted).child(text);
        // Out of the panel while it is drawn, instead of copying a whole report.
        let stage = std::mem::take(&mut self.stage);
        let content = match &stage {
            Stage::Choosing => self.render_options(cx),
            Stage::Starting => waiting("Compilando e iniciando o programa..."),
            Stage::Recording(since) => self.render_recording(*since, cx),
            Stage::Reading => waiting("Lendo o resultado da coleta..."),
            Stage::Report(Some((profile, path))) => self.render_report(profile, path, cx),
            Stage::Report(None) => self.render_counted(cx),
        };
        self.stage = stage;
        let notice = tools_notice(&self.diagnostics, cx);
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus)
            .children(notice)
            .child(div().flex_1().min_h_0().child(content))
    }
}

impl EditorView {
    pub fn diagnostics(&self) -> &Entity<Diagnostics> {
        &self.diagnostics
    }

    /// "Criador de Perfil de Desempenho": always the same tab.
    pub fn show_profiler(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ProfilerPanel> {
        let open = self.profiler.as_ref().and_then(|(panel, _)| panel.upgrade());
        let panel = open.unwrap_or_else(|| {
            let panel = cx.new(|cx| ProfilerPanel::new(self.diagnostics.clone(), cx));
            let subscription = cx.subscribe(&panel, |_, panel, event: &ProfilerEvent, cx| {
                cx.emit(EditorEvent::Profiler(panel, event.clone()));
            });
            self.profiler = Some((panel.downgrade(), subscription));
            self.dock.update(cx, |dock, cx| {
                let handle = panel_handle(panel.clone());
                dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
            });
            panel
        });
        self.show_panel(&panel, DockPlacement::Center, window, cx);
        panel.focus_handle(cx).focus(window, cx);
        panel
    }

    /// A profile read from a file. A recording in progress keeps the tab.
    pub fn show_profile(
        &mut self,
        profile: CpuProfile,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.show_profiler(window, cx);
        panel.update(cx, |panel, cx| {
            if matches!(panel.stage(), Stage::Choosing | Stage::Report(_)) {
                panel.counters = Counters::default();
                panel.set_stage(Stage::Report(Some((profile, path))), cx);
            }
        });
    }
}
