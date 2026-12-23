//! The list of commits, with the graph beside it.

use std::ops::Range;

use gpui_kit::{
    AnyElement, Bounds, ClickEvent, Context, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, PathBuilder, Pixels,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, canvas,
    component::{
        ActiveTheme as _, Icon, IconName, StyledExt as _, h_flex, menu::ContextMenuExt as _,
        scroll::ScrollableElement as _, v_flex,
    },
    div, point,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use jiff::tz::TimeZone;
use olaria_core::vcs::git::{Edge, GraphRow, LogEntry};

use super::{AHEAD, GitRepositoryPanel, LabelKind, RefLabel, Row, Traffic};
use crate::theme::{accents, lane_color, ui, ui_px};

const ROW: f32 = 24.;
const LANE: f32 = 14.;
/// More columns than this would leave no room for the messages.
const MAX_LANES: usize = 14;
const MAX_LABELS: usize = 3;

impl GitRepositoryPanel {
    /// "Entrada" and "Saída", above the history.
    pub(super) fn head_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        if self.history.is_some() {
            return rows;
        }
        for (index, which) in [Traffic::Incoming, Traffic::Outgoing].into_iter().enumerate() {
            let count = self.traffic(which).len();
            if count == 0 {
                continue;
            }
            rows.push(Row::Section(which));
            if self.open_traffic[index] {
                rows.extend((0..count).map(|at| Row::Exchanged(which, at)));
            }
        }
        rows
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let step = match event.keystroke.key.as_str() {
            "up" => -1,
            "down" => 1,
            "pageup" => -20,
            "pagedown" => 20,
            _ => return,
        };
        cx.stop_propagation();
        let selected = self.selected.as_ref();
        let at = self.entries.iter().position(|entry| Some(&entry.commit.hash) == selected);
        let last = self.entries.len().saturating_sub(1);
        let to = at.map_or(0, |at| at.saturating_add_signed(step).min(last));
        if let Some(entry) = self.entries.get(to) {
            self.select(entry.commit.hash.clone(), cx);
        }
    }

    pub(super) fn render_history(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let head = self.head_rows();
        let count = head.len() + self.entries.len();
        let muted = cx.theme().muted_foreground;
        let titles = h_flex()
            .flex_none()
            .h(ui(ROW))
            .px_2()
            .gap_2()
            .text_xs()
            .text_color(muted)
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().flex_none().w(self.graph_size(cx)).child("Grafo"))
            .child(div().flex_1().child("Mensagem"))
            .child(div().flex_none().w(ui(130.)).child("Autor"))
            .child(div().flex_none().w(ui(110.)).child("Data"))
            .child(div().flex_none().w(ui(60.)).child("ID"));
        let empty = (count == 0).then(|| {
            div().p_3().text_color(muted).child(match self.loading {
                Some(_) => "Lendo o histórico...",
                None => "Nenhum commit ainda.",
            })
        });
        v_flex()
            .id("log")
            .size_full()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key))
            .child(titles)
            .children(empty)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        uniform_list(
                            "commits",
                            count,
                            cx.processor(move |this, range: Range<usize>, _, cx| {
                                let near_the_end = range.end + AHEAD > count;
                                if near_the_end && !this.complete && this.can_page() {
                                    this.load_to(this.entries.len(), |_, _| {}, cx);
                                }
                                let row = |at: usize| match head.get(at) {
                                    Some(row) => *row,
                                    None => Row::Commit(at - head.len()),
                                };
                                range.map(|at| this.render_row(at, row(at), cx)).collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .size_full(),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }

    fn can_page(&self) -> bool {
        self.paging.is_none() && self.loading.is_none() && !self.entries.is_empty()
    }

    fn graph_size(&self, cx: &gpui_kit::App) -> Pixels {
        // Wide enough for its title.
        ui_px((self.graph_width.min(MAX_LANES) as f32 * LANE + 4.).max(44.), cx)
    }

    fn render_row(&self, at: usize, row: Row, cx: &mut Context<Self>) -> AnyElement {
        match row {
            Row::Section(which) => self.render_section(at, which, cx),
            Row::Exchanged(which, index) => match self.traffic(which).get(index) {
                Some(entry) => {
                    let what = match which {
                        Traffic::Incoming => "Entrada",
                        Traffic::Outgoing => "Saída",
                    };
                    self.render_commit(at, what, entry, None, cx)
                }
                None => div().into_any_element(),
            },
            Row::Commit(index) => match self.entries.get(index) {
                Some(entry) => {
                    self.render_commit(at, "Commit", entry, self.rows.get(index).cloned(), cx)
                }
                None => div().h(ui(ROW)).into_any_element(),
            },
        }
    }

    fn render_section(&self, at: usize, which: Traffic, cx: &mut Context<Self>) -> AnyElement {
        let (name, index) = match which {
            Traffic::Incoming => ("Entrada", 0),
            Traffic::Outgoing => ("Saída", 1),
        };
        let is_open = self.open_traffic[index];
        let title = format!("{name} ({})", self.traffic(which).len());
        h_flex()
            .id(("log-section", at))
            .aria_label(title.clone())
            .w_full()
            .h(ui(ROW))
            .px_2()
            .gap_1()
            .bg(cx.theme().muted)
            .font_semibold()
            .child(
                Icon::new(if is_open { IconName::ChevronDown } else { IconName::ChevronRight })
                    .size(ui(12.)),
            )
            .child(title)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_traffic[index] = !is_open;
                cx.notify();
            }))
            .test_support()
            .into_any_element()
    }

    fn render_commit(
        &self,
        at: usize,
        what: &str,
        entry: &LogEntry,
        graph: Option<GraphRow>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let commit = &entry.commit;
        let hash = commit.hash.clone();
        let is_selected = self.is_chosen(&hash);
        let menu = self.commit_menu(commit, cx);
        let clicked = hash.clone();
        // The lines of the graph stay whole: they tie together what was found.
        let is_dimmed = self.matches.is_some() && !self.matching.contains(&hash);
        let opacity = if is_dimmed { 0.4 } else { 1. };
        let muted = cx.theme().muted_foreground;
        let time = commit.time.to_zoned(TimeZone::system()).strftime("%d/%m/%Y %H:%M").to_string();
        let labels = self.labels.get(&hash).map(Vec::as_slice).unwrap_or_default();
        let hidden = labels.len().saturating_sub(MAX_LABELS);
        let chips: Vec<_> = labels
            .iter()
            .take(MAX_LABELS)
            .map(|label| render_label(label, cx).into_any_element())
            .collect();
        h_flex()
            .id(("log-row", at))
            .aria_label(format!("{what}: {}", commit.subject))
            .w_full()
            .h(ui(ROW))
            .px_2()
            .gap_2()
            .when(is_selected, |row| row.bg(cx.theme().list_active))
            .when(!is_selected, |row| row.hover(|it| it.bg(cx.theme().list_hover)))
            .child(
                div()
                    .flex_none()
                    .w(self.graph_size(cx))
                    .h_full()
                    .overflow_hidden()
                    .children(graph.map(|graph| drawing(graph, cx))),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .opacity(opacity)
                    .children(chips)
                    .when(hidden > 0, |line| {
                        line.child(div().text_xs().text_color(muted).child(format!("+{hidden}")))
                    })
                    .child(div().min_w_0().truncate().child(commit.subject.clone())),
            )
            .child(
                div()
                    .flex_none()
                    .w(ui(130.))
                    .opacity(opacity)
                    .truncate()
                    .text_color(muted)
                    .child(commit.author.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .w(ui(110.))
                    .opacity(opacity)
                    .text_color(muted)
                    .text_xs()
                    .child(time),
            )
            .child(
                div()
                    .flex_none()
                    .w(ui(60.))
                    .opacity(opacity)
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(commit.short_hash().to_owned()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| {
                    if !this.is_chosen(&clicked) {
                        this.select(clicked.clone(), cx);
                    }
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.focus_handle.focus(window, cx);
                if event.modifiers().control {
                    return this.toggle_mark(&hash, cx);
                }
                this.select(hash.clone(), cx);
                if event.click_count() == 2 {
                    this.compare_with_previous(cx);
                }
            }))
            .test_support()
            .context_menu(menu)
            .into_any_element()
    }
}

fn render_label(label: &RefLabel, cx: &gpui_kit::App) -> impl IntoElement + use<> {
    let colors = accents(cx);
    let color = match label.kind {
        LabelKind::Current | LabelKind::Local => colors.clay,
        LabelKind::Remote => colors.blue,
        LabelKind::Tag => colors.amber,
    };
    div()
        .flex_none()
        .max_w(ui(180.))
        .truncate()
        .px_1p5()
        .text_xs()
        .rounded(ui(8.))
        .border_1()
        .border_color(color)
        .bg(color.opacity(0.12))
        .when(label.kind == LabelKind::Current, |chip| chip.font_semibold())
        .child(label.text.clone())
}

/// One row of the graph. Lines go straight down, and turn at the row of the commit they leave or
/// reach.
fn drawing(row: GraphRow, cx: &gpui_kit::App) -> impl IntoElement + use<> {
    let dark = crate::theme::is_dark(cx);
    let lane = f32::from(ui_px(LANE, cx));
    let paint = move |bounds: Bounds<Pixels>, window: &mut Window| {
        let height = f32::from(bounds.size.height);
        let at =
            |column: usize, y: f32| bounds.origin + point(px((column as f32 + 0.5) * lane), px(y));
        let middle = height / 2.;
        let mut line = |from: (usize, f32), to: (usize, f32), color: Hsla| {
            let mut path = PathBuilder::stroke(px(1.75));
            path.move_to(at(from.0, from.1));
            match from.0 == to.0 {
                true => path.line_to(at(to.0, to.1)),
                false => {
                    let half = (from.1 + to.1) / 2.;
                    path.cubic_bezier_to(at(to.0, to.1), at(from.0, half), at(to.0, half));
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        };
        for edge in &row.edges {
            match *edge {
                Edge::Past { column, color } => {
                    line((column, 0.), (column, height), lane_color(color, dark));
                }
                Edge::In { column, color } => {
                    line((column, 0.), (row.column, middle), lane_color(color, dark));
                }
                Edge::Out { column, color } => {
                    line((row.column, middle), (column, height), lane_color(color, dark));
                }
            }
        }
        let radius = lane * 0.3;
        let corner = at(row.column, middle) - point(px(radius), px(radius));
        let dot = Bounds::new(corner, gpui_kit::size(px(radius * 2.), px(radius * 2.)));
        window
            .paint_quad(gpui_kit::fill(dot, lane_color(row.color, dark)).corner_radii(px(radius)));
    };
    canvas(|_, _, _| {}, move |bounds, _, window, _| paint(bounds, window)).size_full()
}
