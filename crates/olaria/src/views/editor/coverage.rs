//! "Resultados da Cobertura de Código" (OLARIA-068): the covered lines by module, class and
//! method, and the coloring of the code, as in Visual Studio.

use std::{collections::HashSet, path::PathBuf, sync::Arc};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window,
    component::{
        ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, DockPlacement, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{RangeDecoration, RangeDecorationStyle},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use olaria_core::dotnet::coverage::{Counts, Coverage, LineState};

use super::{DocumentPanel, EditorView, document::line_bytes, panel_handle};
use crate::{assets::AppIcon, theme::ui};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverageEvent {
    Open(PathBuf, u32),
    /// "Mostrar coloração da cobertura de código" changed.
    Colors(bool),
}

#[derive(Debug, Clone)]
struct Row {
    key: String,
    label: String,
    depth: usize,
    counts: Counts,
    /// File and line, 0-based, of a method.
    place: Option<(PathBuf, u32)>,
    has_children: bool,
}

pub struct CoveragePanel {
    coverage: Arc<Coverage>,
    colors: bool,
    collapsed: HashSet<String>,
    rows: Vec<Row>,
    focus_handle: FocusHandle,
}

impl EventEmitter<CoverageEvent> for CoveragePanel {}
impl EventEmitter<PanelEvent> for CoveragePanel {}

impl CoveragePanel {
    pub fn new(coverage: Arc<Coverage>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            coverage,
            colors: true,
            collapsed: HashSet::new(),
            rows: Vec::new(),
            focus_handle: cx.focus_handle(),
        };
        this.rebuild();
        this
    }

    pub fn coverage(&self) -> &Arc<Coverage> {
        &self.coverage
    }

    pub fn colors(&self) -> bool {
        self.colors
    }

    /// The rows as they show: the name indented by depth and the covered share.
    pub fn shown_rows(&self) -> Vec<String> {
        let row = |row: &Row| {
            format!("{}{} {}", "  ".repeat(row.depth), row.label, row.counts.percent_label())
        };
        self.rows.iter().map(row).collect()
    }

    pub fn set_coverage(&mut self, coverage: Arc<Coverage>, cx: &mut Context<Self>) {
        self.coverage = coverage;
        self.rebuild();
        cx.notify();
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        for module in &self.coverage.modules {
            let key = module.name.clone();
            let is_open = !self.collapsed.contains(&key);
            rows.push(Row {
                key: key.clone(),
                label: format!("{}.dll", module.name),
                depth: 0,
                counts: module.counts,
                place: None,
                has_children: !module.classes.is_empty(),
            });
            if !is_open {
                continue;
            }
            for class in &module.classes {
                let key = format!("{}|{}", module.name, class.name);
                let is_open = !self.collapsed.contains(&key);
                rows.push(Row {
                    key: key.clone(),
                    label: class.name.clone(),
                    depth: 1,
                    counts: class.counts,
                    place: None,
                    has_children: !class.methods.is_empty(),
                });
                if !is_open {
                    continue;
                }
                for method in &class.methods {
                    rows.push(Row {
                        key: format!("{key}|{}|{}", method.name, method.line),
                        label: format!("{}()", method.name),
                        depth: 2,
                        counts: method.counts,
                        place: Some((method.file.clone(), method.line.saturating_sub(1))),
                        has_children: false,
                    });
                }
            }
        }
        self.rows = rows;
    }

    fn click(&mut self, index: usize, double: bool, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index).cloned() else { return };
        match row.place {
            Some((file, line)) if double => cx.emit(CoverageEvent::Open(file, line)),
            Some(_) => {}
            None => {
                if !self.collapsed.remove(&row.key) {
                    self.collapsed.insert(row.key);
                }
                self.rebuild();
            }
        }
        cx.notify();
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = self.rows[index].clone();
        let arrow = row.has_children.then(|| match self.collapsed.contains(&row.key) {
            true => IconName::ChevronRight,
            false => IconName::ChevronDown,
        });
        let icon = match row.depth {
            0 => AppIcon::Cube,
            1 => AppIcon::Braces,
            _ => AppIcon::Code,
        };
        let number = |text: String| div().w(ui(150.)).flex_none().text_right().child(text);
        Button::new(("coverage-row", index))
            .ghost()
            .w_full()
            .h(ui(24.))
            .px_2()
            .rounded(px(0.))
            .accessibility_label(format!("{}: {}", row.label, row.counts.percent_label()))
            .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, _, cx| {
                this.click(index, event.click_count() == 2, cx);
            }))
            .child(
                h_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .pl(ui(row.depth as f32 * 14.))
                            .child(
                                div()
                                    .flex_none()
                                    .w(ui(12.))
                                    .children(arrow.map(|arrow| Icon::new(arrow).xsmall())),
                            )
                            .child(Icon::new(icon).small().text_color(cx.theme().info))
                            .child(div().min_w_0().truncate().child(row.label.clone())),
                    )
                    .child(number(row.counts.covered.to_string()))
                    .child(number(row.counts.not_covered.to_string()))
                    .child(number(row.counts.percent_label())),
            )
            .into_any_element()
    }
}

/// Background of a line: blue when it ran, beige when only some branches ran and red when it
/// did not run, like Visual Studio's coloring.
pub fn line_color(state: LineState, cx: &App) -> Hsla {
    let color = match state {
        LineState::Covered => cx.theme().info,
        LineState::Partial => cx.theme().warning,
        LineState::NotCovered => cx.theme().danger,
    };
    color.opacity(0.22)
}

impl BasePanel for CoveragePanel {
    fn panel_name(&self) -> &'static str {
        "coverage"
    }

    fn closable(&self, _: &App) -> bool {
        true
    }
}

impl Panel for CoveragePanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Resultados da Cobertura de Código"
    }

    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Resultados da Cobertura de Código".into())
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for CoveragePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CoveragePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let total = self.coverage.counts();
        let muted = cx.theme().muted_foreground;
        let heading = |text: &'static str| {
            div().w(ui(150.)).flex_none().text_right().text_xs().text_color(muted).child(text)
        };
        v_flex()
            .size_full()
            .bg(cx.theme().popover)
            .track_focus(&self.focus_handle)
            .child(
                h_flex()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Button::new("coverage-colors")
                            .ghost()
                            .xsmall()
                            .selected(self.colors)
                            .icon(AppIcon::Highlight)
                            .tooltip("Mostrar coloração da cobertura de código")
                            .accessibility_label("Mostrar coloração da cobertura de código")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.colors = !this.colors;
                                cx.emit(CoverageEvent::Colors(this.colors));
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(muted).child(format!(
                        "Total: {} ({} de {} linhas)",
                        total.percent_label(),
                        total.covered,
                        total.covered + total.not_covered
                    ))),
            )
            .child(
                h_flex()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .gap_1p5()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(div().flex_1().text_xs().text_color(muted).child("Hierarquia"))
                    .child(heading("Cobertas (linhas)"))
                    .child(heading("Não cobertas (linhas)"))
                    .child(heading("Cobertas (% linhas)")),
            )
            .map(|panel| match self.rows.is_empty() {
                true => panel.child(
                    div()
                        .p_3()
                        .text_color(muted)
                        .child("Nenhum relatório de cobertura. O projeto de testes precisa do pacote coverlet.collector."),
                ),
                false => panel.child(
                    uniform_list(
                        "coverage",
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

impl DocumentPanel {
    /// Colors the lines of the file by coverage, or takes the colors away with `None`.
    pub fn set_coverage(&mut self, coverage: Option<&Coverage>, cx: &mut Context<Self>) {
        let path = self.document().path().to_path_buf();
        let lines = coverage.and_then(|coverage| coverage.files.get(&path));
        let text = self.editor.read(cx).text().clone();
        let marks: Vec<_> = lines
            .into_iter()
            .flatten()
            .map(|line| {
                let start = line.line.saturating_sub(1) as usize;
                RangeDecoration::new(line_bytes(&text, start, start + 1))
                    .with_style(RangeDecorationStyle::Fill)
                    .with_color(line_color(line.state, cx))
            })
            .collect();
        match &self.coverage_marks {
            Some(collection) => collection.set(marks, cx),
            None if marks.is_empty() => {}
            None => {
                let collection = self
                    .editor
                    .update(cx, |editor, cx| editor.create_range_decorations_collection(marks, cx));
                self.coverage_marks = Some(collection);
            }
        }
        cx.notify();
    }

    /// Lines colored by coverage, 1-based, for tests.
    pub fn covered_lines(&self, cx: &App) -> usize {
        self.coverage_marks.as_ref().map_or(0, |marks| marks.get_ranges(cx).len())
    }
}

impl EditorView {
    /// Shows the results of a run with coverage and colors the open files.
    pub fn show_coverage(
        &mut self,
        coverage: Coverage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let coverage = Arc::new(coverage);
        let open = self.coverage.as_ref().and_then(|(panel, _)| panel.upgrade());
        let panel = match open {
            Some(panel) => {
                panel.update(cx, |panel, cx| panel.set_coverage(coverage.clone(), cx));
                panel
            }
            None => {
                let panel = cx.new(|cx| CoveragePanel::new(coverage.clone(), cx));
                let subscription =
                    cx.subscribe_in(&panel, window, |this, _, event: &CoverageEvent, _, cx| {
                        match event {
                            CoverageEvent::Open(path, line) => {
                                cx.emit(super::EditorEvent::OpenAt(path.clone(), (*line, 0)));
                            }
                            CoverageEvent::Colors(_) => this.color_coverage(cx),
                        }
                    });
                self.dock.update(cx, |dock, cx| {
                    let handle = panel_handle(panel.clone());
                    dock.add_panel_view(handle, DockPlacement::Bottom, None, window, cx);
                });
                self.coverage = Some((panel.downgrade(), subscription));
                panel
            }
        };
        self.color_coverage(cx);
        self.show_panel(&panel, DockPlacement::Bottom, window, cx);
    }

    pub fn coverage_panel(&self) -> Option<gpui_kit::Entity<CoveragePanel>> {
        self.coverage.as_ref()?.0.upgrade()
    }

    /// The coverage that colors the code, while its results are open and coloring is on.
    fn shown_coverage(&self, cx: &App) -> Option<Arc<Coverage>> {
        let panel = self.coverage.as_ref()?.0.upgrade()?;
        let panel = panel.read(cx);
        panel.colors().then(|| panel.coverage().clone())
    }

    pub(super) fn color_coverage(&mut self, cx: &mut Context<Self>) {
        let coverage = self.shown_coverage(cx);
        let documents: Vec<_> = self.documents().cloned().collect();
        for document in documents {
            document.update(cx, |document, cx| document.set_coverage(coverage.as_deref(), cx));
        }
    }

    /// Colors a file that has just opened.
    pub(super) fn color_new_document(
        &self,
        document: &gpui_kit::Entity<DocumentPanel>,
        cx: &mut Context<Self>,
    ) {
        if let Some(coverage) = self.shown_coverage(cx) {
            document.update(cx, |document, cx| document.set_coverage(Some(&coverage), cx));
        }
    }
}
