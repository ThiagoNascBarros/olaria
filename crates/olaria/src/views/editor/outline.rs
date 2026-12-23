//! Outlining of a tab (OLARIA-031): the regions that collapse, the `Ctrl+M` commands, the label
//! and hint of a collapsed region, the folds kept in the session and the sticky scroll.
//!
//! The kit draws the ⊟/⊞ in the gutter and hides the lines; its candidates come from the
//! tree-sitter of the highlighter. For C# they are replaced by Olaria's (`#region`, `using`,
//! comments and the right header lines), every time the kit puts its own back after a parse.

use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Task,
    TestSupportExt as _,
    component::{
        ActiveTheme as _, h_flex,
        input::{FoldRange, RopeExt as _},
        tooltip::Tooltip,
        v_flex,
    },
    div, px,
};
use olaria_core::editing::outline::{
    self, FoldMark, Region, RegionKind, collapse_to_definitions, region_at, sticky_headers,
};

use super::DocumentPanel;
use crate::theme::{code_size, ui};

/// Lines of a collapsed region shown in its hint, as in Visual Studio.
const HINT_LINES: usize = 25;
/// Wait after typing before finding the regions again.
const OUTLINE_DELAY: Duration = Duration::from_millis(300);
const RESTORE_WINDOW: Duration = Duration::from_secs(3);

/// Label and hint of each collapsed start line, read by the kit's placeholder renderer.
type Labels = Rc<RefCell<HashMap<usize, (SharedString, SharedString)>>>;

pub struct Outline {
    regions: Rc<Vec<Region>>,
    /// Regions made with "Ocultar seleção", start and end line.
    manual: Vec<(u32, u32)>,
    /// "Parar estrutura de tópicos" turns it off until it is started again.
    enabled: bool,
    /// The candidates last given to the kit, to tell when it replaced them.
    applied: Vec<FoldRange>,
    labels: Labels,
    refresh: Task<()>,
    /// Folds the session asks for, applied once the regions are known.
    pending: Vec<u32>,
    /// Start lines folded when last looked at, to tell the session when they change.
    folded: Vec<usize>,
    /// Length of the text the regions came from: until they are redone after an edit, the
    /// kit's shifted candidates are kept, or folds below the edit would be lost.
    source_len: Option<usize>,
    /// The session's folds, for a few seconds after opening: the kit's first parse drops the
    /// ones its tree-sitter lacks (comments, `#region`), so they are put back with Olaria's.
    restoring: Vec<u32>,
    restore_window: Task<()>,
}

impl Outline {
    pub fn new() -> Self {
        Self {
            regions: Rc::default(),
            manual: Vec::new(),
            enabled: true,
            applied: Vec::new(),
            folded: Vec::new(),
            source_len: None,
            restoring: Vec::new(),
            restore_window: Task::ready(()),
            labels: Rc::default(),
            refresh: Task::ready(()),
            pending: Vec::new(),
        }
    }
}

impl DocumentPanel {
    fn is_csharp(&self) -> bool {
        self.visuals_language() == "csharp"
    }

    /// Sets the editor up for outlining: the collapsed marker, the guides and the first regions.
    pub(super) fn init_outline(&mut self, cx: &mut Context<Self>) {
        let labels = self.outline.labels.clone();
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let popover = cx.theme().popover;
        let mono = cx.theme().mono_font_family.clone();
        let renderer = Rc::new(move |line: usize| -> AnyElement {
            let (label, hint) =
                labels.borrow().get(&line).cloned().unwrap_or_else(|| ("...".into(), "".into()));
            let mono = mono.clone();
            div()
                .id(("fold-label", line))
                .ml_2()
                .px_1()
                .border_1()
                .border_color(border)
                .rounded(px(3.))
                .text_color(muted)
                .child(label)
                .tooltip(move |window, cx| {
                    let hint = hint.clone();
                    let mono = mono.clone();
                    Tooltip::element(move |_, _| {
                        div().font_family(mono.clone()).bg(popover).child(hint.clone())
                    })
                    .build(window, cx)
                })
                .into_any_element()
        });
        self.editor.update(cx, |editor, cx| {
            editor.set_fold_placeholder_renderer(Some(renderer), cx);
        });
        if self.is_csharp() {
            let text = self.text(cx);
            self.outline.regions = Rc::new(outline::csharp_regions(&text));
            self.outline.source_len = Some(text.len());
            self.collapse_on_open(cx);
        }
        self.sync_fold_candidates(cx);
    }

    /// "Recolher #regions ao abrir arquivo" and "Recolher usings ao abrir".
    fn collapse_on_open(&mut self, cx: &mut Context<Self>) {
        let options = self.visual_options().clone();
        let lines: Vec<usize> = self
            .outline
            .regions
            .iter()
            .filter(|region| {
                region.kind == RegionKind::Region && options.collapse_regions_on_open
                    || region.kind == RegionKind::Usings && options.collapse_usings_on_open
            })
            .map(|region| region.start_line as usize)
            .collect();
        if !lines.is_empty() {
            self.editor.update(cx, |editor, cx| editor.set_initial_folded_lines(lines, cx));
        }
    }

    /// After an edit: the regions again, off the interface thread.
    pub(super) fn schedule_outline(&mut self, cx: &mut Context<Self>) {
        if !self.is_csharp() {
            return;
        }
        self.outline.restoring.clear();
        let text = self.text(cx);
        let len = text.len();
        let timer = cx.background_executor().timer(OUTLINE_DELAY);
        self.outline.refresh = cx.spawn(async move |this, cx| {
            timer.await;
            let regions = cx.background_spawn(async move { outline::csharp_regions(&text) }).await;
            this.update(cx, |this, cx| {
                this.outline.regions = Rc::new(regions);
                this.outline.source_len = Some(len);
                this.sync_fold_candidates(cx);
            })
            .ok();
        });
    }

    /// Gives the kit Olaria's candidates when they differ from what it has: after a parse of its
    /// highlighter, after an edit, after "Ocultar seleção".
    pub(super) fn sync_fold_candidates(&mut self, cx: &mut Context<Self>) {
        let current = self.editor.read(cx).fold_candidates().to_vec();
        if !self.outline.enabled {
            if !current.is_empty() {
                self.outline.applied.clear();
                self.editor.update(cx, |editor, cx| {
                    editor.unfold_all(cx);
                    editor.apply_highlighter_fold_candidates(Vec::new(), cx);
                });
            }
            return;
        }
        if current == self.outline.applied && self.outline.pending.is_empty() {
            return;
        }
        let len = self.editor.read(cx).text().len();
        if self.is_csharp() && self.outline.source_len.is_some_and(|source| source != len) {
            return;
        }
        let manual = self.outline.manual.iter().map(|&(start, end)| (start as usize, end as usize));
        let wanted: Vec<(usize, usize)> = match self.is_csharp() {
            true => {
                let regions = self.outline.regions.iter();
                regions
                    .map(|region| (region.start_line as usize, region.end_line as usize))
                    .collect()
            }
            // Other languages keep the kit's, without the manual ones it was given before.
            false => current
                .iter()
                .filter(|range| {
                    !self
                        .outline
                        .manual
                        .iter()
                        .any(|&(start, _)| start as usize == range.start_line)
                })
                .map(|range| (range.start_line, range.end_line))
                .collect(),
        };
        // The kit keeps a fold's last line visible; Visual Studio hides it too, up to the `}`.
        let last = self.editor.read(cx).text().lines_len().saturating_sub(1);
        let hide_end = self.is_csharp();
        let mut wanted: Vec<FoldRange> = wanted
            .into_iter()
            .chain(manual)
            .filter(|(start, end)| start < end)
            .map(|(start, end)| match hide_end {
                true => FoldRange::new(start, (end + 1).min(last)),
                false => FoldRange::new(start, end),
            })
            .collect();
        wanted.sort_by(|a, b| a.start_line.cmp(&b.start_line).then(b.end_line.cmp(&a.end_line)));
        wanted.dedup_by_key(|range| range.start_line);
        self.update_labels(cx);
        // The session's folds wait for Olaria's regions, or the kit drops the ones it lacks.
        let ready = !self.is_csharp() || !self.outline.regions.is_empty();
        let mut pending = match ready {
            true => std::mem::take(&mut self.outline.pending),
            false => Vec::new(),
        };
        if current != wanted && ready {
            pending.extend(self.outline.restoring.iter().copied());
        }
        if current != wanted {
            self.outline.applied = wanted.clone();
            self.editor
                .update(cx, |editor, cx| editor.apply_highlighter_fold_candidates(wanted, cx));
        }
        if !pending.is_empty() {
            let lines: Vec<usize> = pending.into_iter().map(|line| line as usize).collect();
            self.editor.update(cx, |editor, cx| editor.set_initial_folded_lines(lines, cx));
        }
    }

    fn update_labels(&self, cx: &App) {
        let text = self.text(cx);
        let lines: Vec<&str> = text.split('\n').collect();
        let hint = |start: u32, end: u32| -> SharedString {
            let shown = lines.iter().skip(start as usize + 1).take((end - start) as usize);
            let shown: Vec<&str> = shown.take(HINT_LINES).copied().collect();
            shown.join("\n").into()
        };
        let mut labels = self.outline.labels.borrow_mut();
        labels.clear();
        for region in self.outline.regions.iter() {
            // The header line stays visible, so a comment or a run of usings shows only "...".
            let label = match region.kind {
                RegionKind::Comment | RegionKind::Usings => SharedString::from("..."),
                _ => SharedString::from(region.label.clone()),
            };
            labels.insert(
                region.start_line as usize,
                (label, hint(region.start_line, region.end_line)),
            );
        }
        for &(start, end) in &self.outline.manual {
            labels.insert(start as usize, ("...".into(), hint(start, end)));
        }
    }

    fn all_regions(&self) -> Vec<(u32, u32)> {
        let manual = self.outline.manual.iter().copied();
        let candidates = self.editor_fold_candidates();
        candidates.into_iter().chain(manual).collect()
    }

    fn editor_fold_candidates(&self) -> Vec<(u32, u32)> {
        let applied = self.outline.applied.iter();
        applied
            .map(|range| {
                (
                    range.start_line as u32,
                    range.end_line.saturating_sub(1).max(range.start_line) as u32,
                )
            })
            .collect()
    }

    fn cursor_line(&self, cx: &App) -> u32 {
        self.editor.read(cx).cursor_position().line
    }

    /// The smallest region at the cursor, as a start line.
    fn current_region(&self, cx: &App) -> Option<u32> {
        let line = self.cursor_line(cx);
        let regions: Vec<Region> = self
            .all_regions()
            .into_iter()
            .map(|(start, end)| Region {
                kind: RegionKind::Block,
                start_line: start,
                end_line: end,
                label: String::new(),
                header_line: start,
            })
            .collect();
        region_at(&regions, line).map(|region| region.start_line)
    }

    fn set_folded(&mut self, line: u32, folded: bool, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.set_folded(line as usize, folded, cx);
        });
    }

    fn is_folded(&self, line: u32, cx: &App) -> bool {
        self.editor.read(cx).display_map().is_folded_at(line as usize)
    }

    /// Ctrl+M, Ctrl+M: the region at the cursor.
    pub fn toggle_outlining_expansion(&mut self, cx: &mut Context<Self>) {
        if let Some(line) = self.current_region(cx) {
            let folded = self.is_folded(line, cx);
            self.set_folded(line, !folded, cx);
        }
    }

    /// Ctrl+M, Ctrl+S and Ctrl+M, Ctrl+E.
    pub fn set_current_region(&mut self, folded: bool, cx: &mut Context<Self>) {
        if let Some(line) = self.current_region(cx) {
            self.set_folded(line, folded, cx);
        }
    }

    /// Ctrl+M, Ctrl+L: collapses everything, or opens everything when something is collapsed.
    pub fn toggle_all_outlining(&mut self, cx: &mut Context<Self>) {
        let any_folded = !self.editor.read(cx).display_map().folded_ranges().is_empty();
        self.editor.update(cx, |editor, cx| match any_folded {
            true => editor.unfold_all(cx),
            false => editor.fold_all(cx),
        });
    }

    /// Ctrl+M, Ctrl+O: members collapse, types stay open.
    pub fn collapse_to_definitions(&mut self, cx: &mut Context<Self>) {
        let lines = match self.is_csharp() {
            true => collapse_to_definitions(&self.outline.regions),
            // Without Olaria's regions, the second level is the closest: the members of a type.
            false => {
                self.editor.update(cx, |editor, cx| editor.fold_at_level(2, cx));
                return;
            }
        };
        self.editor.update(cx, |editor, cx| {
            editor.unfold_all(cx);
            for line in lines {
                editor.set_folded(line as usize, true, cx);
            }
        });
    }

    /// Ctrl+M, Ctrl+H: the selected lines become a region of their own, collapsed.
    pub fn hide_selection(&mut self, cx: &mut Context<Self>) {
        let (start, end) = {
            let editor = self.editor.read(cx);
            let range = editor.selected_range();
            let text = editor.text();
            (
                text.offset_to_point(range.start).row as u32,
                text.offset_to_point(range.end).row as u32,
            )
        };
        if start >= end {
            return;
        }
        self.outline.manual.retain(|&(other, _)| other != start);
        self.outline.manual.push((start, end));
        self.outline.applied.clear();
        self.sync_fold_candidates(cx);
        self.set_folded(start, true, cx);
    }

    /// Ctrl+M, Ctrl+U: removes the manual region at the cursor.
    pub fn stop_hiding_current(&mut self, cx: &mut Context<Self>) {
        let line = self.cursor_line(cx);
        let Some(index) =
            self.outline.manual.iter().position(|&(start, end)| start <= line && line <= end)
        else {
            return;
        };
        let (start, _) = self.outline.manual.remove(index);
        self.set_folded(start, false, cx);
        self.outline.applied.clear();
        self.sync_fold_candidates(cx);
    }

    /// Ctrl+M, Ctrl+P: stops outlining, or starts it again.
    pub fn toggle_outlining(&mut self, cx: &mut Context<Self>) {
        self.outline.enabled = !self.outline.enabled;
        self.outline.manual.clear();
        self.outline.applied.clear();
        if self.outline.enabled {
            // The next parse of the kit, or this, brings the candidates back.
            self.outline.applied = vec![FoldRange::new(0, 0)];
        }
        self.sync_fold_candidates(cx);
    }

    pub fn is_outlining(&self) -> bool {
        self.outline.enabled
    }

    /// Collapsed regions, for the session.
    /// Tells the tab list, which saves the session, when the collapsed regions changed.
    pub(super) fn report_folds(&mut self, cx: &mut Context<Self>) {
        let folded: Vec<usize> = {
            let editor = self.editor.read(cx);
            editor.display_map().folded_ranges().iter().map(|range| range.start_line).collect()
        };
        if folded != self.outline.folded {
            self.outline.folded = folded;
            cx.emit(super::DocumentEvent::FoldsChanged);
        }
    }

    pub fn fold_marks(&self, cx: &App) -> Vec<FoldMark> {
        let text = self.text(cx);
        let editor = self.editor.read(cx);
        let folded = editor.display_map().folded_ranges();
        folded.iter().filter_map(|range| FoldMark::new(&text, range.start_line as u32)).collect()
    }

    /// Folds saved in the session, on lines whose text is still the same.
    pub fn restore_folds(&mut self, marks: &[FoldMark], cx: &mut Context<Self>) {
        let text = self.text(cx);
        self.outline.pending =
            marks.iter().filter(|mark| mark.matches(&text)).map(|mark| mark.line).collect();
        self.outline.restoring = self.outline.pending.clone();
        let timer = cx.background_executor().timer(RESTORE_WINDOW);
        self.outline.restore_window = cx.spawn(async move |this, cx| {
            timer.await;
            this.update(cx, |this, _| this.outline.restoring.clear()).ok();
        });
        self.sync_fold_candidates(cx);
    }

    /// The faixa of the sticky scroll over the top of the code, as in Visual Studio 2026.
    pub(super) fn render_sticky(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let options = self.visual_options();
        if !options.sticky_scroll || !self.outline.enabled || self.outline.regions.is_empty() {
            return None;
        }
        let max = options.sticky_lines.clamp(1, 10) as usize;
        let editor = self.editor.read(cx);
        let line_height = editor.line_height()?;
        let gutter = editor.text_origin_offset()?;
        // A row only partly visible at the top still counts as covered.
        let scrolled = f64::from(f32::from(line_height)) > 0.0
            && (-editor.scroll_y_f64()) % f64::from(f32::from(line_height)) > 1.0;
        // The rows above a member are not code: its line is still to come.
        let map = editor.display_map();
        let row = (-editor.scroll_y_f64() / f64::from(f32::from(line_height))).floor() as usize;
        let top = map.display_row_to_buffer_line(row) as u32;
        let first = top + u32::from(scrolled && !map.is_spacer_row(row));
        let headers = sticky_headers(&self.outline.regions, first, max);
        if headers.is_empty() {
            return None;
        }
        let text = self.text(cx);
        let lines: Vec<&str> = text.split('\n').collect();
        let theme = cx.theme();
        let (background, border, muted, mono) = (
            theme.background,
            theme.border,
            theme.muted_foreground,
            theme.mono_font_family.clone(),
        );
        let rows = headers.into_iter().map(|line| {
            let content = lines.get(line as usize).copied().unwrap_or_default();
            let content = content.trim_end_matches('\r').to_owned();
            h_flex()
                .id(("sticky-line", line as usize))
                .aria_label(format!("Rolagem fixa: linha {}", line + 1))
                .test_support()
                .h(line_height)
                .cursor_pointer()
                .hover(|row| row.bg(border.opacity(0.3)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to((line, 0), window, cx);
                    this.focus(window, cx);
                }))
                .child(
                    div()
                        .flex_none()
                        .w(gutter)
                        .pr(ui(14.))
                        .text_right()
                        .text_color(muted)
                        .child((line + 1).to_string()),
                )
                .child(
                    div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(content),
                )
        });
        Some(
            v_flex()
                .id("sticky-scroll")
                .absolute()
                .top_0()
                .left_0()
                .right(ui(14.))
                .font_family(mono)
                .text_size(code_size(cx))
                .bg(background)
                .border_b_1()
                .border_color(border)
                .shadow_sm()
                .children(rows),
        )
    }
}
