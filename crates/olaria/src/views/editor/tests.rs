//! Test Explorer and the result of the selected test.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::Duration,
};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
        StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use olaria_core::dotnet::{
    playlist,
    test_explorer::{self, GroupBy, Node, NodeKey, View},
    testing::{Outcome, TestId, TestMethod, TestResult, stack_frames},
};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestsEvent {
    Run(Vec<TestId>),
    Debug(Vec<TestId>),
    Open(PathBuf, u32),
    /// Another test was selected, and its result should appear.
    Selected,
    /// "Nova lista de reprodução" with these tests.
    NewPlaylist(Vec<TestId>),
    AddToPlaylist(PathBuf, Vec<TestId>),
    OpenPlaylist(PathBuf),
}

#[derive(Debug, Clone)]
struct Row {
    node: Node,
    outcome: Option<Outcome>,
    duration: Duration,
    is_running: bool,
}

pub struct TestsPanel {
    tests: Vec<TestMethod>,
    results: HashMap<TestId, Vec<TestResult>>,
    running: HashSet<TestId>,
    /// What ran last, for "Repetir a última execução".
    last_run: Vec<TestId>,
    view: View,
    search: Entity<InputState>,
    collapsed: HashSet<NodeKey>,
    selected: Option<NodeKey>,
    rows: Vec<Row>,
    /// The `.playlist` and `.runsettings` files of the solution.
    playlists: Vec<PathBuf>,
    run_settings: Vec<PathBuf>,
    /// The playlist shown, with the full names of its tests.
    playlist: Option<(PathBuf, HashSet<String>)>,
    focus_handle: FocusHandle,
    _search: Subscription,
}

impl EventEmitter<TestsEvent> for TestsPanel {}
impl EventEmitter<PanelEvent> for TestsPanel {}

pub fn outcome_icon(outcome: Option<Outcome>, cx: &App) -> (AppIcon, Hsla) {
    match outcome {
        Some(Outcome::Passed) => (AppIcon::Checkmark, cx.theme().success),
        Some(Outcome::Failed) => (AppIcon::Error, cx.theme().danger),
        Some(Outcome::Skipped) => (AppIcon::Subtract, cx.theme().warning),
        None => (AppIcon::Beaker, cx.theme().muted_foreground),
    }
}

pub fn duration_label(duration: Duration) -> String {
    match duration.as_millis() {
        0 => "< 1 ms".to_owned(),
        millis @ 1..1000 => format!("{millis} ms"),
        _ => format!("{:.1} s", duration.as_secs_f64()).replace('.', ","),
    }
}

fn state_label(outcome: Option<Outcome>) -> &'static str {
    match outcome {
        Some(Outcome::Passed) => "aprovado",
        Some(Outcome::Failed) => "com falha",
        Some(Outcome::Skipped) => "ignorado",
        None => "não executado",
    }
}

impl TestsPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar testes"));
        let subscription = cx.subscribe(&search, |this, search, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.view.query = search.read(cx).value().to_string();
                this.rebuild(cx);
            }
        });
        Self {
            tests: Vec::new(),
            results: HashMap::new(),
            running: HashSet::new(),
            last_run: Vec::new(),
            view: View::default(),
            search,
            collapsed: HashSet::new(),
            selected: None,
            rows: Vec::new(),
            playlists: Vec::new(),
            run_settings: Vec::new(),
            playlist: None,
            focus_handle: cx.focus_handle(),
            _search: subscription,
        }
    }

    pub fn is_running(&self) -> bool {
        !self.running.is_empty()
    }

    pub fn tests(&self) -> &[TestMethod] {
        &self.tests
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn last_run(&self) -> &[TestId] {
        &self.last_run
    }

    /// The rows as they show, indented by depth: for tests and accessibility.
    pub fn shown_rows(&self) -> Vec<String> {
        let row = |row: &Row| format!("{}{}", "  ".repeat(row.node.depth), row.node.label);
        self.rows.iter().map(row).collect()
    }

    pub fn playlists(&self) -> &[PathBuf] {
        &self.playlists
    }

    pub fn run_settings(&self) -> &[PathBuf] {
        &self.run_settings
    }

    pub fn set_files(
        &mut self,
        playlists: Vec<PathBuf>,
        run_settings: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.playlists = playlists;
        self.run_settings = run_settings;
        cx.notify();
    }

    pub fn playlist(&self) -> Option<&std::path::Path> {
        self.playlist.as_ref().map(|(path, _)| path.as_path())
    }

    /// Shows only the tests of a playlist, or all of them again with `None`.
    pub fn set_playlist(
        &mut self,
        playlist: Option<(PathBuf, Vec<String>)>,
        cx: &mut Context<Self>,
    ) {
        self.playlist = playlist.map(|(path, names)| (path, names.into_iter().collect()));
        self.rebuild(cx);
    }

    /// The tests of the selected row, for a playlist.
    fn selected_tests(&self) -> Vec<TestId> {
        let row = self.rows.iter().find(|row| Some(&row.node.key) == self.selected.as_ref());
        row.map(|row| row.node.tests.clone()).unwrap_or_default()
    }

    pub fn set_tests(&mut self, tests: Vec<TestMethod>, cx: &mut Context<Self>) {
        if tests != self.tests {
            self.tests = tests;
            self.rebuild(cx);
        }
    }

    pub fn set_group(&mut self, group: GroupBy, cx: &mut Context<Self>) {
        self.view.group = group;
        self.collapsed.clear();
        self.rebuild(cx);
    }

    /// Shows or hides the tests in a state, as the counters of Visual Studio's bar do.
    pub fn toggle_state(&mut self, outcome: Option<Outcome>, cx: &mut Context<Self>) {
        let filter = &mut self.view.filter;
        let shown = match outcome {
            Some(Outcome::Passed) => &mut filter.passed,
            Some(Outcome::Failed) => &mut filter.failed,
            Some(Outcome::Skipped) => &mut filter.skipped,
            None => &mut filter.not_run,
        };
        *shown = !*shown;
        self.rebuild(cx);
    }

    /// Marks what is running. Previous results of the same tests stop being valid.
    pub fn start(&mut self, tests: Vec<TestId>, cx: &mut Context<Self>) {
        for test in &tests {
            self.results.remove(test);
        }
        self.last_run.clone_from(&tests);
        self.running = tests.into_iter().collect();
        self.rebuild(cx);
    }

    pub fn finish(&mut self, results: Vec<TestResult>, cx: &mut Context<Self>) {
        self.finish_quietly(results, cx);
        cx.emit(TestsEvent::Selected);
    }

    /// Like [`Self::finish`], without bringing the result panel forward: a run with coverage
    /// shows its own results.
    pub fn finish_quietly(&mut self, results: Vec<TestResult>, cx: &mut Context<Self>) {
        self.running.clear();
        for result in results {
            self.results.entry(result.id.clone()).or_default().push(result);
        }
        self.rebuild(cx);
    }

    /// Methods by status: passed, failed and skipped.
    pub fn counts(&self) -> (usize, usize, usize) {
        let count = |wanted| {
            let outcomes = self.tests.iter().map(|test| self.outcome(&test.id));
            outcomes.filter(|outcome| *outcome == Some(wanted)).count()
        };
        (count(Outcome::Passed), count(Outcome::Failed), count(Outcome::Skipped))
    }

    fn not_run(&self) -> usize {
        self.tests.iter().filter(|test| self.outcome(&test.id).is_none()).count()
    }

    pub fn failed(&self) -> Vec<TestId> {
        let ids = self.tests.iter().map(|test| &test.id);
        ids.filter(|id| self.outcome(id) == Some(Outcome::Failed)).cloned().collect()
    }

    /// Results of the selected test, or of the first one that failed.
    pub fn shown_results(&self) -> Vec<TestResult> {
        if let Some(id) = self.selected.as_ref().and_then(NodeKey::test)
            && let Some(results) = self.results.get(id)
        {
            return results.clone();
        }
        let failed = self.failed();
        let results = failed.iter().filter_map(|id| self.results.get(id));
        results.flatten().filter(|r| r.outcome == Outcome::Failed).cloned().collect()
    }

    /// The worst status among the method's cases.
    pub fn outcome(&self, id: &TestId) -> Option<Outcome> {
        self.results.get(id)?.iter().map(|result| result.outcome).min()
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let in_playlist: Vec<TestMethod>;
        let tests = match &self.playlist {
            Some((_, names)) => {
                in_playlist = self
                    .tests
                    .iter()
                    .filter(|test| names.contains(&playlist::test_name(&test.id)))
                    .cloned()
                    .collect();
                &in_playlist
            }
            None => &self.tests,
        };
        let nodes = test_explorer::build(tests, |id| self.outcome(id), &self.view, &self.collapsed);
        self.rows = nodes
            .into_iter()
            .map(|node| {
                let outcomes = node.tests.iter().filter_map(|id| self.outcome(id));
                let results = node.tests.iter().filter_map(|id| self.results.get(id)).flatten();
                Row {
                    outcome: outcomes.min(),
                    duration: results.map(|result| result.duration).sum(),
                    is_running: node.tests.iter().any(|id| self.running.contains(id)),
                    node,
                }
            })
            .collect();
        cx.notify();
    }

    fn click(&mut self, index: usize, double: bool, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index).cloned() else { return };
        self.selected = Some(row.node.key.clone());
        match row.node.place {
            Some((file, line)) if double => cx.emit(TestsEvent::Open(file, line)),
            Some(_) => cx.emit(TestsEvent::Selected),
            None => {
                if !self.collapsed.remove(&row.node.key) {
                    self.collapsed.insert(row.node.key);
                }
                self.rebuild(cx);
            }
        }
        cx.notify();
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = self.rows[index].clone();
        let node = &row.node;
        let is_selected = self.selected.as_ref() == Some(&node.key);
        let arrow = node.place.is_none().then(|| match self.collapsed.contains(&node.key) {
            true => IconName::ChevronRight,
            false => IconName::ChevronDown,
        });
        let (icon, color) = outcome_icon(row.outcome, cx);
        let state = if row.is_running { "executando" } else { state_label(row.outcome) };
        let label = node.label.clone();
        let is_busy = !self.running.is_empty();
        let action =
            |id: &'static str, icon: AppIcon, color: Hsla, verb: &str, event: TestsEvent| {
                Button::new((id, index))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(icon).text_color(color))
                    .tooltip(verb.to_owned())
                    .accessibility_label(format!("{verb} {label}"))
                    .disabled(is_busy)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
            };
        let run = TestsEvent::Run(node.tests.clone());
        let debug = TestsEvent::Debug(node.tests.clone());
        // A trait group or a state: its icon says what it groups.
        let is_group = matches!(node.key, NodeKey::Group(_));
        h_flex()
            .w_full()
            .h(ui(26.))
            .pr_1()
            .when(is_selected, |line| line.bg(cx.theme().list_active))
            .child(
                Button::new(("test", index))
                    .ghost()
                    .flex_1()
                    .min_w_0()
                    .h(ui(26.))
                    .px_2()
                    .rounded(px(0.))
                    .accessibility_label(format!("{}: {state}", node.label))
                    .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, _, cx| {
                        this.click(index, event.click_count() == 2, cx);
                    }))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_1p5()
                            .pl(ui(node.depth as f32 * 14.))
                            .child(
                                div()
                                    .flex_none()
                                    .w(ui(12.))
                                    .children(arrow.map(|arrow| Icon::new(arrow).xsmall())),
                            )
                            .child(match (row.is_running, is_group) {
                                (true, _) => Spinner::new().xsmall().into_any_element(),
                                (false, true) if self.view.group == GroupBy::Trait => {
                                    Icon::new(AppIcon::Tag)
                                        .small()
                                        .text_color(cx.theme().muted_foreground)
                                        .into_any_element()
                                }
                                (false, _) => {
                                    Icon::new(icon).small().text_color(color).into_any_element()
                                }
                            })
                            .child(div().flex_1().min_w_0().truncate().child(node.label.clone()))
                            .when(row.outcome.is_some() && !is_selected, |line| {
                                line.child(
                                    div()
                                        .flex_none()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(duration_label(row.duration)),
                                )
                            }),
                    ),
            )
            .when(is_selected, |line| {
                line.child(action("run", AppIcon::Play, cx.theme().success, "Executar", run))
                    .child(action("debug", AppIcon::Bug, cx.theme().info, "Depurar", debug))
            })
            .into_any_element()
    }

    /// Visual Studio's bar: run buttons, the counters that filter by state, grouping and search.
    fn render_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let (passed, failed, skipped) = self.counts();
        let not_run = self.not_run();
        let is_busy = !self.running.is_empty();
        let filter = self.view.filter;
        let counter = |id: &'static str, outcome: Option<Outcome>, count: usize, shown: bool| {
            let (icon, color) = outcome_icon(outcome, cx);
            let name = match outcome {
                Some(Outcome::Passed) => "aprovados",
                Some(Outcome::Failed) => "com falha",
                Some(Outcome::Skipped) => "ignorados",
                None => "não executados",
            };
            Button::new(id)
                .ghost()
                .xsmall()
                .selected(shown)
                .icon(Icon::new(icon).text_color(color))
                .label(count.to_string())
                .tooltip(format!("Mostrar os testes {name}"))
                .accessibility_label(format!("Testes {name}"))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_state(outcome, cx)))
        };
        let this = cx.entity();
        let group = self.view.group;
        let grouping = Button::new("test-group")
            .ghost()
            .xsmall()
            .icon(AppIcon::Organization)
            .tooltip(format!("Agrupar por: {}", group.label()))
            .accessibility_label("Agrupar por")
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for choice in GroupBy::ALL {
                    let this = this.clone();
                    let item = PopupMenuItem::new(choice.label()).checked(choice == group);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| this.set_group(choice, cx));
                    }));
                }
                menu
            });
        let tool = |id: &'static str, icon: AppIcon, label: &'static str, disabled: bool| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(label)
                .accessibility_label(label)
                .disabled(is_busy || disabled)
        };
        v_flex()
            .flex_none()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .p_1()
                    .gap_1()
                    .child(
                        Button::new("run-all")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(AppIcon::Play).text_color(cx.theme().success))
                            .tooltip("Executar todos os testes (Ctrl+R, A)")
                            .accessibility_label("Executar tudo")
                            .disabled(is_busy || self.tests.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let all = this.tests.iter().map(|test| test.id.clone()).collect();
                                cx.emit(TestsEvent::Run(all));
                            })),
                    )
                    .child(
                        tool(
                            "run-failed",
                            AppIcon::Refresh,
                            "Executar os que falharam",
                            failed == 0,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.emit(TestsEvent::Run(this.failed()));
                        })),
                    )
                    .child(
                        tool(
                            "run-last",
                            AppIcon::History,
                            "Repetir a última execução",
                            self.last_run.is_empty(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.emit(TestsEvent::Run(this.last_run.clone()));
                        })),
                    )
                    .child(div().w(px(1.)).h(ui(16.)).mx_1().bg(cx.theme().border))
                    .child(counter("show-passed", Some(Outcome::Passed), passed, filter.passed))
                    .child(counter("show-failed", Some(Outcome::Failed), failed, filter.failed))
                    .child(counter("show-skipped", Some(Outcome::Skipped), skipped, filter.skipped))
                    .child(counter("show-not-run", None, not_run, filter.not_run))
                    .child(div().flex_1())
                    .child(self.render_playlists(cx))
                    .child(grouping),
            )
            .children(self.playlist.as_ref().map(|(path, _)| {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                h_flex()
                    .px_2()
                    .pb_1()
                    .gap_1()
                    .text_xs()
                    .child(Icon::new(AppIcon::TextBulletList).xsmall())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("Lista de reprodução: {name}")),
                    )
                    .child(
                        Button::new("show-all-tests")
                            .link()
                            .xsmall()
                            .label("Mostrar todos os testes")
                            .on_click(cx.listener(|this, _, _, cx| this.set_playlist(None, cx))),
                    )
            }))
            .child(
                div().px_1().pb_1().child(
                    Input::new(&self.search)
                        .small()
                        .id("test-search")
                        .aria_label("Pesquisar testes")
                        .prefix(Icon::new(AppIcon::Search).xsmall())
                        .cleanable(true),
                ),
            )
            .into_any_element()
    }
}

impl TestsPanel {
    /// "Lista de reprodução": a new one with the selected tests, adding to one, or opening one.
    fn render_playlists(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let selected = self.selected_tests();
        let playlists = self.playlists.clone();
        Button::new("test-playlists")
            .ghost()
            .xsmall()
            .icon(AppIcon::TextBulletList)
            .tooltip("Lista de reprodução")
            .accessibility_label("Lista de reprodução")
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                let name = |path: &PathBuf| {
                    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
                };
                let emit = |event: TestsEvent| {
                    let this = this.clone();
                    move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                        this.update(cx, |_, cx| cx.emit(event.clone()));
                    }
                };
                let new = PopupMenuItem::new("Nova lista de reprodução com o selecionado")
                    .disabled(selected.is_empty())
                    .on_click(emit(TestsEvent::NewPlaylist(selected.clone())));
                menu = menu.item(new);
                for path in &playlists {
                    let add =
                        PopupMenuItem::new(format!("Adicionar o selecionado a {}", name(path)))
                            .disabled(selected.is_empty())
                            .on_click(emit(TestsEvent::AddToPlaylist(
                                path.clone(),
                                selected.clone(),
                            )));
                    menu = menu.item(add);
                }
                if !playlists.is_empty() {
                    menu = menu.separator();
                }
                for path in &playlists {
                    let open = PopupMenuItem::new(format!("Abrir {}", name(path)))
                        .on_click(emit(TestsEvent::OpenPlaylist(path.clone())));
                    menu = menu.item(open);
                }
                menu
            })
            .into_any_element()
    }
}

impl BasePanel for TestsPanel {
    fn panel_name(&self) -> &'static str {
        "tests"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for TestsPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match self.counts().1 {
            0 => SharedString::from("Testes"),
            failed => format!("Testes ({failed})").into(),
        }
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for TestsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TestsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = self.render_bar(cx);
        let empty = match self.tests.is_empty() {
            true => "Nenhum teste encontrado. A Olaria reconhece xUnit, NUnit e MSTest.",
            false => "Nenhum teste corresponde à pesquisa e aos filtros.",
        };
        v_flex().size_full().bg(cx.theme().popover).track_focus(&self.focus_handle).child(bar).map(
            |panel| match self.rows.is_empty() {
                true => {
                    panel.child(div().p_3().text_color(cx.theme().muted_foreground).child(empty))
                }
                false => panel.child(
                    uniform_list(
                        "tests",
                        self.rows.len(),
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            range.map(|index| this.render_row(index, cx)).collect::<Vec<_>>()
                        }),
                    )
                    .flex_1(),
                ),
            },
        )
    }
}

/// Results drawn at once; a larger list would make the panel slow.
const SHOWN_RESULTS: usize = 50;

/// "Resultado do teste" (Test result) panel: the message and the location of the failure.
pub struct TestResultPanel {
    tests: Entity<TestsPanel>,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<PanelEvent> for TestResultPanel {}

impl TestResultPanel {
    pub fn new(tests: Entity<TestsPanel>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&tests, |_, _, cx| cx.notify());
        Self { tests, focus_handle: cx.focus_handle(), _subscription: subscription }
    }

    fn render_result(
        &self,
        index: usize,
        result: TestResult,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (icon, color) = outcome_icon(Some(result.outcome), cx);
        let frames = stack_frames(&result.stack);
        let muted = cx.theme().muted_foreground;
        let mono = cx.theme().mono_font_family.clone();
        let heading = |text: &'static str| {
            div().pl(ui(24.)).pt_1().text_xs().font_semibold().text_color(muted).child(text)
        };
        let this = cx.entity();
        let frame_rows: Vec<AnyElement> = frames
            .into_iter()
            .enumerate()
            .map(|(number, frame)| match frame.place {
                // A frame with a place opens it, like the links of Visual Studio's Test Detail.
                Some((path, line)) => {
                    let this = this.clone();
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let place = format!("{name}, linha {}", line + 1);
                    h_flex()
                        .pl(ui(18.))
                        .child(
                            Button::new(SharedString::from(format!("frame-{index}-{number}")))
                                .link()
                                .xsmall()
                                .label(frame.text)
                                .tooltip(place.clone())
                                .accessibility_label(place)
                                .on_click(move |_, _, cx| {
                                    let open = TestsEvent::Open(path.clone(), line);
                                    this.update(cx, |this, cx| {
                                        this.tests.update(cx, |_, cx| cx.emit(open));
                                    });
                                }),
                        )
                        .into_any_element()
                }
                None => div()
                    .pl(ui(24.))
                    .text_xs()
                    .text_color(muted)
                    .font_family(mono.clone())
                    .child(frame.text)
                    .into_any_element(),
            })
            .collect();
        let output = result.output.trim().to_owned();
        let tests = self.tests.read(cx).tests();
        let traits = tests
            .iter()
            .find(|test| test.id == result.id)
            .map(|test| test.traits.iter().map(|it| it.label()).collect::<Vec<_>>().join(", "));
        let traits = traits.filter(|it| !it.is_empty());
        v_flex()
            .gap_1()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_2()
                    .child(Icon::new(icon).small().text_color(color))
                    .child(div().font_semibold().child(result.name))
                    .child(div().text_color(muted).child(duration_label(result.duration)))
                    .children(traits.map(|traits| {
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(muted)
                            .child(Icon::new(AppIcon::Tag).xsmall())
                            .child(traits)
                    })),
            )
            .when(!result.message.is_empty(), |item| {
                item.child(heading("Mensagem:")).child(
                    div()
                        .pl(ui(24.))
                        .font_family(mono.clone())
                        .child(result.message.trim().to_owned()),
                )
            })
            .when(!frame_rows.is_empty(), |item| {
                item.child(heading("Rastreamento de pilha:")).children(frame_rows)
            })
            .when(!output.is_empty(), |item| {
                item.child(heading("Saída padrão:"))
                    .child(div().pl(ui(24.)).font_family(mono.clone()).child(output))
            })
    }
}

impl BasePanel for TestResultPanel {
    fn panel_name(&self) -> &'static str {
        "test-result"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for TestResultPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Resultado do teste"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for TestResultPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TestResultPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let results = self.tests.read(cx).shown_results();
        let (passed, failed, _) = self.tests.read(cx).counts();
        let empty = match (passed, failed) {
            (0, 0) => "Escolha um teste já executado.".to_owned(),
            (1, 0) => "1 teste aprovado, nenhuma falha.".to_owned(),
            (_, 0) => format!("{passed} testes aprovados, nenhuma falha."),
            _ => "Este teste ainda não foi executado.".to_owned(),
        };
        let hidden = results.len().saturating_sub(SHOWN_RESULTS);
        let items: Vec<_> = results
            .into_iter()
            .take(SHOWN_RESULTS)
            .enumerate()
            .map(|(index, result)| self.render_result(index, result, cx))
            .collect();
        v_flex().size_full().bg(editor_background(cx)).track_focus(&self.focus_handle).map(
            |panel| match items.is_empty() {
                true => {
                    panel.child(div().p_3().text_color(cx.theme().muted_foreground).child(empty))
                }
                false => panel.child(
                    v_flex().flex_1().min_h_0().overflow_y_scrollbar().children(items).when(
                        hidden > 0,
                        |list| {
                            list.child(
                                div()
                                    .p_3()
                                    .child(format!("E mais {hidden}. Escolha um teste na lista.")),
                            )
                        },
                    ),
                ),
            },
        )
    }
}
