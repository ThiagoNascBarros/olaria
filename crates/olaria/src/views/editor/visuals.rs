//! Visual aids of a code tab (OLARIA-038): bracket pairs colored by level, the pair next to the
//! cursor, occurrences of the symbol under the cursor and spaces at the end of lines.
//!
//! The kit draws the decorations; this module decides which ones. The decision functions are pure,
//! so the tests use plain text instead of a window.

use std::{ops::Range, rc::Rc, time::Duration};

use anyhow::Result;
use gpui_kit::{
    App, AppContext as _, Context, HighlightStyle, Task, UnderlineStyle, Window,
    component::input::{
        RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, Rope, RopeExt as _,
        TextDecoration, TextDecorationCollection,
    },
    px,
};
use olaria_core::{
    config::settings::{EditorOptions, EditorVisuals},
    editing::{
        brackets::{Brackets, Pair, Syntax},
        occurrences,
    },
};

use super::DocumentPanel;
use crate::theme::{EditorColors, editor_colors};

/// Pause after typing before the pairs are found again.
pub const SCAN_DELAY: Duration = Duration::from_millis(50);
/// Pause after the cursor stops before the references appear, like Visual Studio.
pub const REFERENCE_DELAY: Duration = Duration::from_millis(250);
/// Lines decorated above and below the visible ones, so scrolling a little shows no gap.
pub const MARGIN_LINES: usize = 200;

/// An occurrence of the symbol under the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub range: Range<usize>,
    /// Where the symbol is assigned, which gets a stronger shade.
    pub write: bool,
}

/// Who knows the real references of a symbol, like Roslyn for C#. Without one, the editor uses
/// the occurrences of the same word.
pub trait ReferenceSource {
    /// `None` when it cannot answer now, like before the server starts.
    fn references(
        &self,
        text: &Rope,
        offset: usize,
        cx: &mut App,
    ) -> Option<Task<Result<Vec<Reference>>>>;
}

/// Lines to decorate for what is on screen.
pub fn line_window(visible: Range<usize>, line_count: usize) -> Range<usize> {
    visible.start.saturating_sub(MARGIN_LINES)..(visible.end + MARGIN_LINES).min(line_count)
}

/// Colors of the pairs inside `window`, a byte range, and the wavy line under orphans.
pub fn bracket_marks(
    brackets: &Brackets,
    window: Range<usize>,
    colors: &EditorColors,
) -> Vec<TextDecoration> {
    let mut marks: Vec<_> = brackets
        .delimiters_in(window.clone())
        .map(|(at, depth)| {
            let style = HighlightStyle {
                color: Some(colors.brackets[depth % colors.brackets.len()]),
                ..Default::default()
            };
            TextDecoration::new(at..at + 1, style)
        })
        .collect();
    let orphans = brackets.orphans.iter().filter(|at| window.contains(*at));
    marks.extend(orphans.map(|&at| {
        let underline =
            UnderlineStyle { thickness: px(1.), color: Some(colors.orphan), wavy: true };
        TextDecoration::new(
            at..at + 1,
            HighlightStyle { underline: Some(underline), ..Default::default() },
        )
    }));
    marks.sort_by_key(|mark| mark.range.start);
    marks
}

/// Backgrounds: spaces at the end of lines, then references, then the pair on top.
pub fn background_marks(
    matched: Option<Pair>,
    references: &[Reference],
    trailing: &[Range<usize>],
    colors: &EditorColors,
) -> Vec<RangeDecoration> {
    let fill = |range: Range<usize>, color| {
        RangeDecoration::new(range).with_style(RangeDecorationStyle::Fill).with_color(color)
    };
    let mut marks: Vec<_> =
        trailing.iter().map(|range| fill(range.clone(), colors.trailing)).collect();
    marks.extend(references.iter().map(|reference| {
        let color = if reference.write { colors.reference_write } else { colors.reference };
        fill(reference.range.clone(), color)
    }));
    if let Some(pair) = matched {
        for at in [pair.open, pair.close] {
            marks.push(fill(at..at + 1, colors.bracket_match));
        }
    }
    marks
}

/// What a tab shows, and the decorations it has set.
pub struct Visuals {
    options: EditorVisuals,
    language: &'static str,
    syntax: Option<Syntax>,
    /// Columns that the `.editorconfig` asks for; they win over the option.
    file_guides: Vec<usize>,
    /// Ctrl+E Ctrl+W in this tab, over the option.
    word_wrap: Option<bool>,
    brackets: Brackets,
    references: Vec<Reference>,
    source: Option<Rc<dyn ReferenceSource>>,
    marks: Option<(TextDecorationCollection, RangeDecorationCollection)>,
    /// Lines decorated, and the cursor the decorations were made for.
    lines: Range<usize>,
    cursor: Option<usize>,
    scan: Task<()>,
    lookup: Task<()>,
}

impl Visuals {
    pub fn new(language: &'static str, file_guides: Vec<usize>) -> Self {
        Self {
            options: EditorVisuals::default(),
            language,
            syntax: Syntax::for_language(language),
            file_guides,
            word_wrap: None,
            brackets: Brackets::default(),
            references: Vec::new(),
            source: None,
            marks: None,
            lines: 0..0,
            cursor: None,
            scan: Task::ready(()),
            lookup: Task::ready(()),
        }
    }
}

impl DocumentPanel {
    pub(super) fn visuals_language(&self) -> &'static str {
        self.visuals.language
    }

    pub fn visual_options(&self) -> &EditorVisuals {
        &self.visuals.options
    }

    pub fn word_wrap(&self) -> bool {
        self.visuals.word_wrap.unwrap_or(self.visuals.options.word_wrap)
    }

    /// Columns with a guide in this tab.
    pub fn column_guides(&self) -> &[usize] {
        match self.visuals.file_guides.is_empty() {
            true => &self.visuals.options.column_guides,
            false => &self.visuals.file_guides,
        }
    }

    /// Whether the guides come from the option, which the context menu can change.
    pub fn visuals_follow_options(&self) -> bool {
        self.visuals.file_guides.is_empty()
    }

    pub fn brackets(&self) -> &Brackets {
        &self.visuals.brackets
    }

    pub fn references(&self) -> &[Reference] {
        &self.visuals.references
    }

    pub fn set_reference_source(&mut self, source: Option<Rc<dyn ReferenceSource>>) {
        self.visuals.source = source;
        self.visuals.cursor = None;
    }

    /// Applies the options, for this tab's language, right away.
    pub fn set_visual_options(
        &mut self,
        options: &EditorOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = options.for_language(self.visuals.language);
        let changed_wrap = options.word_wrap != self.visuals.options.word_wrap;
        self.visuals.options = options;
        if changed_wrap {
            // A new default replaces what was toggled in the tab, like in Visual Studio.
            self.visuals.word_wrap = None;
        }
        self.apply_layout_options(window, cx);
        self.visuals.cursor = None;
        self.visuals.lines = 0..0;
        self.schedule_scan(Duration::ZERO, cx);
        self.refresh_overview(cx);
        self.sync_minimap(cx);
    }

    /// Ctrl+E Ctrl+W: only this tab.
    pub fn toggle_word_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visuals.word_wrap = Some(!self.word_wrap());
        self.apply_layout_options(window, cx);
    }

    fn apply_layout_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (wrap, whitespace) = (self.word_wrap(), self.visuals.options.show_whitespace);
        self.editor.update(cx, |editor, cx| {
            editor.set_soft_wrap(wrap, window, cx);
            editor.set_show_whitespaces(whitespace, window, cx);
        });
        cx.notify();
    }

    /// The text changed: the pairs are found again after a pause, outside the interface thread.
    pub(super) fn schedule_scan(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let Some(syntax) = self.visuals.syntax.filter(|_| self.wants_brackets()) else {
            self.visuals.brackets = Brackets::default();
            self.redecorate(cx);
            return;
        };
        let text = self.editor.read(cx).text().to_string();
        self.visuals.scan = cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let brackets = cx.background_spawn(async move { Brackets::scan(&text, syntax) }).await;
            this.update(cx, |this, cx| {
                this.visuals.brackets = brackets;
                this.redecorate(cx);
            })
            .ok();
        });
    }

    fn wants_brackets(&self) -> bool {
        let options = &self.visuals.options;
        options.bracket_colors || options.bracket_match
    }

    /// Something in the editor changed: the cursor may have moved or the view scrolled.
    pub(super) fn on_editor_notified(&mut self, cx: &mut Context<Self>) {
        let (cursor, window) = {
            let editor = self.editor.read(cx);
            let lines = editor.text().lines_len();
            let window = editor.visible_row_range().map(|visible| line_window(visible, lines));
            (editor.cursor(), window)
        };
        let scrolled_out = window.is_some_and(|window| {
            let decorated = &self.visuals.lines;
            window.start < decorated.start || window.end > decorated.end
        });
        if Some(cursor) != self.visuals.cursor {
            self.visuals.cursor = Some(cursor);
            cx.emit(super::DocumentEvent::CursorMoved);
            self.signature_after_move(cx);
            self.schedule_references(cursor, cx);
            self.redecorate(cx);
        } else if scrolled_out {
            self.redecorate(cx);
        }
    }

    fn schedule_references(&mut self, cursor: usize, cx: &mut Context<Self>) {
        if !self.visuals.options.highlight_references {
            self.visuals.references.clear();
            self.visuals.lookup = Task::ready(());
            return;
        }
        let text = self.editor.read(cx).text().clone();
        // Moving away from the symbol takes the highlight away at once.
        let word = word_around(&text, cursor);
        let still_on_it = self
            .visuals
            .references
            .iter()
            .any(|r| r.range.contains(&cursor) || r.range.end == cursor);
        if word.is_none() || !still_on_it {
            self.visuals.references.clear();
        }
        let Some(word) = word else {
            self.visuals.lookup = Task::ready(());
            return;
        };
        let source = self.visuals.source.clone();
        self.visuals.lookup = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REFERENCE_DELAY).await;
            let asked = this
                .update(cx, |_, cx| source.and_then(|source| source.references(&text, cursor, cx)))
                .ok()
                .flatten();
            let found = match asked {
                Some(task) => task.await.ok(),
                None => None,
            };
            let found = match found {
                Some(found) => found,
                // Without the server, or when it fails, the same word in the file.
                None => {
                    let source = text.to_string();
                    let name = source[word].to_owned();
                    let ranges = cx
                        .background_spawn(async move { occurrences::occurrences(&source, &name) })
                        .await;
                    // A word that appears only here, like a keyword, is not worth a highlight.
                    let ranges = if ranges.len() < 2 { Vec::new() } else { ranges };
                    ranges.into_iter().map(|range| Reference { range, write: false }).collect()
                }
            };
            this.update(cx, |this, cx| {
                let current = this.editor.read(cx).cursor();
                if current == cursor {
                    this.visuals.references = found;
                    this.redecorate(cx);
                }
            })
            .ok();
        });
    }

    /// Sets the decorations for what is on screen.
    fn redecorate(&mut self, cx: &mut Context<Self>) {
        let colors = editor_colors(cx);
        let options = self.visuals.options.clone();
        let (window, bytes, cursor, trailing) = {
            let editor = self.editor.read(cx);
            let text = editor.text();
            let lines = text.lines_len();
            let visible = editor.visible_row_range().unwrap_or(0..lines.min(100));
            let window = line_window(visible, lines);
            let end = match window.end >= lines {
                true => text.len(),
                false => text.line_start_offset(window.end),
            };
            let bytes = text.line_start_offset(window.start)..end;
            let trailing = match options.highlight_trailing_whitespace {
                true => trailing_in(text, &bytes),
                false => Vec::new(),
            };
            (window, bytes, editor.cursor(), trailing)
        };
        let brackets = &self.visuals.brackets;
        let text_marks = match options.bracket_colors {
            true => bracket_marks(brackets, bytes, &colors),
            false => Vec::new(),
        };
        let matched = brackets.at_cursor(cursor).filter(|_| options.bracket_match);
        let references = match options.highlight_references {
            true => &self.visuals.references[..],
            false => &[],
        };
        let range_marks = background_marks(matched, references, &trailing, &colors);
        self.visuals.lines = window;
        match &self.visuals.marks {
            Some((text, ranges)) => {
                text.set(text_marks, cx);
                ranges.set(range_marks, cx);
            }
            None => {
                let marks = self.editor.update(cx, |editor, cx| {
                    let text = editor.create_decorations_collection(text_marks, cx);
                    (text, editor.create_range_decorations_collection(range_marks, cx))
                });
                self.visuals.marks = Some(marks);
            }
        }
    }

    /// Ctrl+]: to the other delimiter of the pair next to the cursor.
    pub fn go_to_pair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.editor.read(cx).cursor();
        if let Some(target) = self.visuals.brackets.partner(cursor) {
            self.move_cursor(target, window, cx);
        }
    }

    /// Ctrl+Shift+↓ / ↑: the next or previous reference, going around.
    pub fn step_reference(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.editor.read(cx).cursor();
        let ranges: Vec<_> = self.visuals.references.iter().map(|r| r.range.clone()).collect();
        if let Some(range) = occurrences::step(&ranges, cursor, forward) {
            self.move_cursor(range.start, window, cx);
        }
    }

    fn move_cursor(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            let position = editor.text().offset_to_position(offset);
            editor.set_cursor_position(position, window, cx);
        });
    }
}

/// The symbol at the cursor, reading only its line.
pub(super) fn word_around(text: &Rope, cursor: usize) -> Option<Range<usize>> {
    let row = text.offset_to_point(cursor).row;
    let start = text.line_start_offset(row);
    let line = text.slice_line(row).to_string();
    let word = occurrences::word_at(&line, cursor.checked_sub(start)?)?;
    Some(word.start + start..word.end + start)
}

fn trailing_in(text: &Rope, bytes: &Range<usize>) -> Vec<Range<usize>> {
    let slice = text.slice(bytes.clone()).to_string();
    let found = occurrences::trailing_whitespace(&slice);
    found.into_iter().map(|range| range.start + bytes.start..range.end + bytes.start).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::editor_colors_for;

    fn colors() -> EditorColors {
        editor_colors_for(true)
    }

    #[test]
    fn pairs_cycle_through_three_colors_and_orphans_get_a_wavy_line() {
        let text = "a(b[c{d(e)}]) )";
        let brackets = Brackets::scan(text, Syntax::CSharp);
        let colors = colors();
        let marks = bracket_marks(&brackets, 0..text.len(), &colors);
        let found: Vec<_> = marks.iter().map(|mark| (mark.range.start, mark.style.color)).collect();
        let [gold, orchid, blue] = colors.brackets;
        assert_eq!(
            found[..4],
            [(1, Some(gold)), (3, Some(orchid)), (5, Some(blue)), (7, Some(gold))]
        );
        let orphan = marks.last().unwrap();
        assert_eq!(orphan.range, 14..15);
        assert!(orphan.style.underline.is_some_and(|line| line.wavy));
    }

    #[test]
    fn only_the_window_is_decorated() {
        let text = "(a)\n(b)\n(c)";
        let brackets = Brackets::scan(text, Syntax::CSharp);
        let marks = bracket_marks(&brackets, 4..8, &colors());
        let starts: Vec<_> = marks.iter().map(|mark| mark.range.start).collect();
        assert_eq!(starts, [4, 6]);
        assert_eq!(line_window(300..340, 10_000), 100..540);
        assert_eq!(line_window(0..40, 120), 0..120);
    }

    #[test]
    fn writes_get_a_stronger_shade_and_the_pair_paints_last() {
        let colors = colors();
        let references =
            [Reference { range: 0..4, write: true }, Reference { range: 10..14, write: false }];
        let pair = Pair { open: 20, close: 25, depth: 0 };
        let marks = background_marks(Some(pair), &references, &[30..32, 40..41], &colors);
        let found: Vec<_> = marks.iter().map(|mark| (mark.range().clone(), mark.color())).collect();
        assert_eq!(
            found,
            [
                (30..32, Some(colors.trailing)),
                (40..41, Some(colors.trailing)),
                (0..4, Some(colors.reference_write)),
                (10..14, Some(colors.reference)),
                (20..21, Some(colors.bracket_match)),
                (25..26, Some(colors.bracket_match)),
            ]
        );
        assert!(marks.iter().all(|mark| mark.style() == RangeDecorationStyle::Fill));
    }

    #[test]
    fn the_word_is_read_from_its_line() {
        let text = Rope::from("um\nvar nome = 1;\n");
        assert_eq!(word_around(&text, 9), Some(7..11));
        assert_eq!(word_around(&text, 14), None);
    }

    #[test]
    fn trailing_spaces_keep_their_place_in_the_file() {
        let text = Rope::from("a \nb  \nc ");
        assert_eq!(trailing_in(&text, &(3..text.len())), [4..6, 8..9]);
    }
}
