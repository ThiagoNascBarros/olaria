//! Gerenciador de Testes e o resultado do teste escolhido.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    time::Duration,
};

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        scroll::ScrollableElement as _,
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use olaria_core::dotnet::testing::{Outcome, TestId, TestMethod, TestResult, stack_location};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestsEvent {
    Run(Vec<TestId>),
    Debug(Vec<TestId>),
    Open(PathBuf, u32),
    /// Outro teste foi escolhido, e o resultado dele deve aparecer.
    Selected,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum RowKey {
    Project(PathBuf),
    Class(PathBuf, String),
    Method(TestId),
}

#[derive(Debug, Clone)]
struct Row {
    key: RowKey,
    label: SharedString,
    outcome: Option<Outcome>,
    duration: Duration,
    is_running: bool,
    /// Testes que esta linha representa.
    tests: Vec<TestId>,
    /// Arquivo e linha, para um método.
    place: Option<(PathBuf, u32)>,
}

pub struct TestsPanel {
    tests: Vec<TestMethod>,
    results: HashMap<TestId, Vec<TestResult>>,
    running: HashSet<TestId>,
    collapsed: HashSet<RowKey>,
    selected: Option<RowKey>,
    rows: Vec<Row>,
    focus_handle: FocusHandle,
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

impl TestsPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            tests: Vec::new(),
            results: HashMap::new(),
            running: HashSet::new(),
            collapsed: HashSet::new(),
            selected: None,
            rows: Vec::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn is_running(&self) -> bool {
        !self.running.is_empty()
    }

    pub fn tests(&self) -> &[TestMethod] {
        &self.tests
    }

    pub fn set_tests(&mut self, tests: Vec<TestMethod>, cx: &mut Context<Self>) {
        if tests != self.tests {
            self.tests = tests;
            self.rebuild(cx);
        }
    }

    /// Marca o que está rodando. Os resultados anteriores dos mesmos testes deixam de valer.
    pub fn start(&mut self, tests: Vec<TestId>, cx: &mut Context<Self>) {
        for test in &tests {
            self.results.remove(test);
        }
        self.running = tests.into_iter().collect();
        self.rebuild(cx);
    }

    pub fn finish(&mut self, results: Vec<TestResult>, cx: &mut Context<Self>) {
        self.running.clear();
        for result in results {
            self.results.entry(result.id.clone()).or_default().push(result);
        }
        self.rebuild(cx);
        cx.emit(TestsEvent::Selected);
    }

    /// Métodos por situação: aprovados, com falha e ignorados.
    pub fn counts(&self) -> (usize, usize, usize) {
        let count = |wanted| {
            let outcomes = self.tests.iter().map(|test| self.outcome(&test.id));
            outcomes.filter(|outcome| *outcome == Some(wanted)).count()
        };
        (count(Outcome::Passed), count(Outcome::Failed), count(Outcome::Skipped))
    }

    pub fn failed(&self) -> Vec<TestId> {
        let ids = self.tests.iter().map(|test| &test.id);
        ids.filter(|id| self.outcome(id) == Some(Outcome::Failed)).cloned().collect()
    }

    /// Resultados do teste escolhido, ou do primeiro que falhou.
    pub fn shown_results(&self) -> Vec<TestResult> {
        if let Some(RowKey::Method(id)) = &self.selected
            && let Some(results) = self.results.get(id)
        {
            return results.clone();
        }
        let failed = self.failed();
        let results = failed.iter().filter_map(|id| self.results.get(id));
        results.flatten().filter(|r| r.outcome == Outcome::Failed).cloned().collect()
    }

    /// A pior situação entre os casos do método.
    fn outcome(&self, id: &TestId) -> Option<Outcome> {
        self.results.get(id)?.iter().map(|result| result.outcome).min()
    }

    fn row(&self, key: RowKey, label: impl Into<SharedString>, tests: Vec<TestId>) -> Row {
        let outcomes: Vec<_> = tests.iter().filter_map(|id| self.outcome(id)).collect();
        let results = tests.iter().filter_map(|id| self.results.get(id)).flatten();
        Row {
            key,
            label: label.into(),
            outcome: outcomes.into_iter().min(),
            duration: results.map(|result| result.duration).sum(),
            is_running: tests.iter().any(|id| self.running.contains(id)),
            tests,
            place: None,
        }
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let mut projects: BTreeMap<&PathBuf, BTreeMap<&str, Vec<&TestMethod>>> = BTreeMap::new();
        for test in &self.tests {
            let classes = projects.entry(&test.id.project).or_default();
            classes.entry(&test.id.class).or_default().push(test);
        }
        let ids = |tests: &[&TestMethod]| -> Vec<TestId> {
            tests.iter().map(|test| test.id.clone()).collect()
        };
        let mut rows = Vec::new();
        for (project, classes) in projects {
            let key = RowKey::Project(project.clone());
            let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let all: Vec<_> = classes.values().flatten().copied().collect();
            let is_collapsed = self.collapsed.contains(&key);
            rows.push(self.row(key, name, ids(&all)));
            if is_collapsed {
                continue;
            }
            for (class, tests) in classes {
                let key = RowKey::Class(project.clone(), class.to_owned());
                let name = tests.first().map(|test| test.id.class_name().replace('+', "."));
                let is_collapsed = self.collapsed.contains(&key);
                rows.push(self.row(key, name.unwrap_or_default(), ids(&tests)));
                if is_collapsed {
                    continue;
                }
                for test in tests {
                    let key = RowKey::Method(test.id.clone());
                    let mut row = self.row(key, test.id.method.clone(), vec![test.id.clone()]);
                    let line = u32::try_from(test.line).unwrap_or_default();
                    row.place = Some((test.file.clone(), line));
                    rows.push(row);
                }
            }
        }
        self.rows = rows;
        cx.notify();
    }

    fn click(&mut self, index: usize, double: bool, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index).cloned() else { return };
        self.selected = Some(row.key.clone());
        match row.place {
            Some((file, line)) if double => cx.emit(TestsEvent::Open(file, line)),
            Some(_) => cx.emit(TestsEvent::Selected),
            None => {
                if !self.collapsed.remove(&row.key) {
                    self.collapsed.insert(row.key);
                }
                self.rebuild(cx);
            }
        }
        cx.notify();
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = self.rows[index].clone();
        let is_selected = self.selected.as_ref() == Some(&row.key);
        let depth = match row.key {
            RowKey::Project(_) => 0.,
            RowKey::Class(..) => 1.,
            RowKey::Method(_) => 2.,
        };
        let arrow = row.place.is_none().then(|| match self.collapsed.contains(&row.key) {
            true => IconName::ChevronRight,
            false => IconName::ChevronDown,
        });
        let (icon, color) = outcome_icon(row.outcome, cx);
        let state = match (row.is_running, row.outcome) {
            (true, _) => "executando",
            (false, Some(Outcome::Passed)) => "aprovado",
            (false, Some(Outcome::Failed)) => "com falha",
            (false, Some(Outcome::Skipped)) => "ignorado",
            (false, None) => "não executado",
        };
        let label = row.label.clone();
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
        let run = TestsEvent::Run(row.tests.clone());
        let debug = TestsEvent::Debug(row.tests.clone());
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
                    .accessibility_label(format!("{}: {state}", row.label))
                    .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, _, cx| {
                        this.click(index, event.click_count() == 2, cx);
                    }))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_1p5()
                            .pl(ui(depth * 14.))
                            .child(
                                div()
                                    .flex_none()
                                    .w(ui(12.))
                                    .children(arrow.map(|arrow| Icon::new(arrow).xsmall())),
                            )
                            .child(match row.is_running {
                                true => Spinner::new().xsmall().into_any_element(),
                                false => {
                                    Icon::new(icon).small().text_color(color).into_any_element()
                                }
                            })
                            .child(div().flex_1().min_w_0().truncate().child(row.label.clone()))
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
        let (passed, failed, skipped) = self.counts();
        let is_busy = !self.running.is_empty();
        let counter = |outcome, count: usize| {
            let (icon, color) = outcome_icon(Some(outcome), cx);
            h_flex()
                .gap_1()
                .text_xs()
                .child(Icon::new(icon).xsmall().text_color(color))
                .child(count.to_string())
        };
        let counters = [
            counter(Outcome::Passed, passed),
            counter(Outcome::Failed, failed),
            counter(Outcome::Skipped, skipped),
        ];
        v_flex()
            .size_full()
            .bg(cx.theme().popover)
            .track_focus(&self.focus_handle)
            .child(
                h_flex()
                    .flex_none()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Button::new("run-all")
                            .small()
                            .outline()
                            .icon(Icon::new(AppIcon::Play).text_color(cx.theme().success))
                            .label("Executar tudo")
                            .disabled(is_busy || self.tests.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let all = this.tests.iter().map(|test| test.id.clone()).collect();
                                cx.emit(TestsEvent::Run(all));
                            })),
                    )
                    .child(
                        Button::new("run-failed")
                            .small()
                            .ghost()
                            .icon(AppIcon::Refresh)
                            .tooltip("Executar de novo os que falharam")
                            .accessibility_label("Executar os que falharam")
                            .disabled(is_busy || failed == 0)
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.emit(TestsEvent::Run(this.failed()));
                            })),
                    )
                    .child(div().flex_1())
                    .children(counters),
            )
            .map(|panel| match self.rows.is_empty() {
                true => {
                    panel.child(div().p_3().text_color(cx.theme().muted_foreground).child(
                        "Nenhum teste encontrado. A Olaria reconhece xUnit, NUnit e MSTest.",
                    ))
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
            })
    }
}

/// Resultados desenhados de uma vez; uma lista maior deixaria o painel lento.
const SHOWN_RESULTS: usize = 50;

/// Painel "Resultado do teste": a mensagem e o lugar da falha.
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
        let place = stack_location(&result.stack);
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
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(duration_label(result.duration)),
                    ),
            )
            .when(!result.message.is_empty(), |item| {
                item.child(
                    div()
                        .pl(ui(24.))
                        .font_family(cx.theme().mono_font_family.clone())
                        .child(result.message.trim().to_owned()),
                )
            })
            .children(place.map(|(path, line)| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let label = format!("{name}, linha {}", line + 1);
                h_flex().pl(ui(18.)).child(
                    Button::new(("place", index)).link().xsmall().label(label).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let open = TestsEvent::Open(path.clone(), line);
                            this.tests.update(cx, |_, cx| cx.emit(open));
                        }),
                    ),
                )
            }))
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
