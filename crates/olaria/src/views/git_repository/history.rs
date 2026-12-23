//! The list of commits, with the graph beside it.

use std::ops::Range;

use gpui_kit::{
    AnyElement, Bounds, ClickEvent, Context, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, PathBuilder, Pixels, Size,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, canvas,
    component::{
        ActiveTheme as _, Icon, IconName, StyledExt as _, h_flex, menu::ContextMenuExt as _,
        scroll::ScrollableElement as _, tooltip::Tooltip, v_flex,
    },
    container_query, div, point,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use jiff::tz::TimeZone;
use olaria_core::vcs::git::{Commit, Edge, GraphRow, LogEntry};

use super::{AHEAD, GitRepositoryPanel, LabelKind, RefLabel, Row, Traffic};
use crate::{
    theme::{accents, lane_color, ui, ui_px},
    views::columns::{Column, Fit, column_cell, column_title, fit_columns},
};

const ROW: f32 = 24.;
const LANE: f32 = 14.;
/// More columns than this would leave no room for the messages.
const MAX_LANES: usize = 14;
const MAX_LABELS: usize = 3;
const GAP: f32 = 8.;
/// What the message needs to be of any use. The other columns give way to it.
const MESSAGE: f32 = 240.;
/// Under this, one label is enough beside the message.
const NARROW_MESSAGE: f32 = 320.;

const GRAPH: usize = 0;
const AUTHOR: usize = 1;
const DATE: usize = 2;
const HASH: usize = 3;

/// The date and the hash say the least, and the details have them.
fn columns(graph: f32) -> [Column; 4] {
    [
        Column {
            name: "git.graph",
            title: "Grafo",
            width: graph,
            min: 44.,
            rank: None,
            leads: true,
        },
        Column::new("git.author", "Autor", 130., 64., 3),
        Column::new("git.date", "Data", 110., 40., 2),
        Column::new("git.hash", "ID", 60., 60., 1),
    ]
}

/// The date with as much of it as the column shows.
fn date(commit: &Commit, width: f32) -> String {
    let format = match width {
        105.0.. => "%d/%m/%Y %H:%M",
        66.0.. => "%d/%m/%Y",
        _ => "%d/%m",
    };
    commit.time.to_zoned(TimeZone::system()).strftime(format).to_string()
}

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
        let list = cx.processor(|this, size: Size<Pixels>, _, cx| this.render_list(size, cx));
        container_query(list)
    }

    fn render_list(&self, size: Size<Pixels>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let head = self.head_rows();
        let count = head.len() + self.entries.len();
        let muted = cx.theme().muted_foreground;
        let columns = columns(self.graph_width.min(MAX_LANES) as f32 * LANE + 4.);
        // The padding of the rows.
        let room = size.width - ui_px(16., cx);
        let fitted = fit_columns(&columns, room, GAP, MESSAGE, cx);
        let title = |at: usize| {
            let width = fitted.widths[at]?;
            Some(column_title(&columns[at], width, columns[at].title, cx))
        };
        let titles = h_flex()
            .flex_none()
            .h(ui(ROW))
            .px_2()
            .gap(ui(GAP))
            .text_xs()
            .text_color(muted)
            .border_b_1()
            .border_color(cx.theme().border)
            .children(title(GRAPH))
            .child(div().flex_1().min_w_0().truncate().child("Mensagem"))
            .children([AUTHOR, DATE, HASH].map(title).into_iter().flatten());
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
                                range
                                    .map(|at| this.render_row(at, row(at), &fitted, cx))
                                    .collect::<Vec<_>>()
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

    fn render_row(
        &self,
        at: usize,
        row: Row,
        fitted: &Fit<4>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match row {
            Row::Section(which) => self.render_section(at, which, cx),
            Row::Exchanged(which, index) => match self.traffic(which).get(index) {
                Some(entry) => {
                    let what = match which {
                        Traffic::Incoming => "Entrada",
                        Traffic::Outgoing => "Saída",
                    };
                    self.render_commit(at, what, (entry, None), fitted, cx)
                }
                None => div().into_any_element(),
            },
            Row::Commit(index) => match self.entries.get(index) {
                Some(entry) => {
                    let graph = self.rows.get(index).cloned();
                    self.render_commit(at, "Commit", (entry, graph), fitted, cx)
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
        (entry, graph): (&LogEntry, Option<GraphRow>),
        fitted: &Fit<4>,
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
        let labels = self.labels.get(&hash).map(Vec::as_slice).unwrap_or_default();
        let is_narrow = fitted.main < NARROW_MESSAGE;
        let shown = if is_narrow { 1 } else { MAX_LABELS };
        let hidden = labels.len().saturating_sub(shown);
        let chips: Vec<_> = labels
            .iter()
            .take(shown)
            .map(|label| render_label(label, is_narrow, cx).into_any_element())
            .collect();
        // What has no column of its own shows when the pointer rests on the row.
        let hint = fitted.widths.contains(&None).then(|| {
            let (author, date) = (&commit.author, date(commit, f32::MAX));
            format!("{}\n{author}, {date}, {}", commit.subject, commit.short_hash())
        });
        let cell =
            |at: usize| Some(column_cell(fitted.widths[at]?).opacity(opacity).text_color(muted));
        h_flex()
            .id(("log-row", at))
            .aria_label(format!("{what}: {}", commit.subject))
            .w_full()
            .h(ui(ROW))
            .px_2()
            .gap(ui(GAP))
            .when_some(hint, |row, hint| {
                row.tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
            })
            .when(is_selected, |row| row.bg(cx.theme().list_active))
            .when(!is_selected, |row| row.hover(|it| it.bg(cx.theme().list_hover)))
            .child(
                div()
                    .flex_none()
                    .w(ui(fitted.widths[GRAPH].unwrap_or_default()))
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
                    .child(div().flex_1().min_w_0().truncate().child(commit.subject.clone())),
            )
            .children(cell(AUTHOR).map(|cell| cell.child(commit.author.clone())))
            .children(cell(DATE).map(|cell| {
                let width = fitted.widths[DATE].unwrap_or_default();
                cell.text_xs().child(date(commit, width))
            }))
            .children(cell(HASH).map(|cell| {
                cell.text_xs()
                    .text_color(cx.theme().foreground)
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(commit.short_hash().to_owned())
            }))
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

fn render_label(label: &RefLabel, is_narrow: bool, cx: &gpui_kit::App) -> impl IntoElement + use<> {
    let colors = accents(cx);
    let color = match label.kind {
        LabelKind::Current | LabelKind::Local => colors.clay,
        LabelKind::Remote => colors.blue,
        LabelKind::Tag => colors.amber,
    };
    div()
        .flex_none()
        .max_w(ui(if is_narrow { 96. } else { 180. }))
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
