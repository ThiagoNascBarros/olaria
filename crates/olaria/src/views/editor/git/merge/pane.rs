//! One of the three editors of the merge editor.

use std::{cell::Cell, collections::BTreeMap, ops::Range, rc::Rc};

use gpui_kit::{
    App, AppContext as _, Bounds, Context, Entity, Hsla, Pixels, Point, Window,
    component::{
        ActiveTheme as _,
        input::{
            EditorState, LineDecoration, LineDecorationCollection, LineDecorationProvider,
            RopeExt as _, Spacer, SpacerProvider,
        },
    },
    px,
};
use olaria_core::vcs::git::{Merge, MergeSide, Region};

use super::{CURRENT, INCOMING, Mark, MergePanel, mark_of};

/// How the lines of an editor go with the ones of the others.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Layout {
    marks: Vec<(Range<usize>, Mark)>,
    /// The line, whether the empty rows are above it, and how many they are.
    spacers: BTreeMap<(usize, bool), (usize, Option<Mark>)>,
}

pub(super) fn lines_of(region: &Region, pane: usize) -> Range<usize> {
    match pane {
        INCOMING => region.side(MergeSide::Incoming),
        CURRENT => region.side(MergeSide::Current),
        _ => region.result.clone(),
    }
}

/// How many rows a region takes in each of the three.
fn height(region: &Region) -> usize {
    region.incoming.len().max(region.current.len()).max(region.result.len())
}

/// The row where a region starts, counting the empty ones.
pub(super) fn row_of(merge: &Merge, index: usize) -> usize {
    merge.regions()[..index].iter().map(height).sum()
}

pub(super) fn layout(merge: &Merge, pane: usize) -> Layout {
    let mut layout = Layout::default();
    for region in merge.regions() {
        let (lines, mark) = (lines_of(region, pane), mark_of(region, pane));
        layout.marks.extend(mark.map(|mark| (lines.clone(), mark)));
        let missing = height(region) - lines.len();
        if missing > 0 {
            let place = (lines.end.saturating_sub(1), lines.end == 0);
            let (rows, shown) = layout.spacers.entry(place).or_default();
            *rows += missing;
            *shown = shown.or(mark);
        }
    }
    layout
}

fn color(mark: Mark, cx: &App) -> Hsla {
    let theme = cx.theme();
    match mark {
        Mark::Pending => theme.warning.opacity(0.28),
        Mark::Picked => theme.success.opacity(0.2),
        Mark::Left => theme.muted_foreground.opacity(0.12),
        Mark::Joined => theme.info.opacity(0.12),
    }
}

impl LineDecorationProvider for Layout {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let mut found = Vec::new();
        for (lines, mark) in &self.marks {
            let shown = lines.start.max(rows.start)..lines.end.min(rows.end);
            let color = color(*mark, cx);
            found.extend(shown.map(|row| LineDecoration::new(row).with_background(color)));
        }
        found
    }
}

impl SpacerProvider for Layout {
    fn spacers(&self, lines: Range<usize>, cx: &App) -> Vec<Spacer> {
        let inside = self.spacers.iter().filter(|((line, _), _)| lines.contains(line));
        inside
            .map(|((line, above), (rows, mark))| {
                let spacer = match above {
                    true => Spacer::above(*line, *rows),
                    false => Spacer::below(*line, *rows),
                };
                match mark {
                    Some(mark) => spacer.with_background(color(*mark, cx)),
                    None => spacer,
                }
            })
            .collect()
    }
}

pub(super) struct Pane {
    pub editor: Entity<EditorState>,
    marks: LineDecorationCollection,
    /// The corner of what is drawn over the editor.
    pub corner: Rc<Cell<Option<Point<Pixels>>>>,
    /// Where it was scrolled to when last looked at.
    seen: Pixels,
    /// The next scroll is not of the user: it follows another editor.
    follows: bool,
}

impl Pane {
    pub fn new(
        language: &'static str,
        text: String,
        window: &mut Window,
        cx: &mut Context<MergePanel>,
    ) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .soft_wrap(false)
                .default_value(text)
        });
        let marks = editor.update(cx, |editor, cx| {
            editor.create_line_decorations_collection(Rc::new(Layout::default()), cx)
        });
        Self { editor, marks, corner: Rc::default(), seen: px(0.), follows: false }
    }

    pub fn arrange(&self, layout: Layout, cx: &mut App) {
        let layout = Rc::new(layout);
        self.marks.set_provider(layout.clone(), cx);
        self.editor.update(cx, |editor, cx| editor.set_spacer_provider(Some(layout), cx));
    }

    /// Where the user scrolled to, if it was the user.
    pub fn scrolled(&mut self, cx: &App) -> Option<Pixels> {
        let offset = self.editor.read(cx).scroll_offset().y;
        if offset == self.seen {
            return None;
        }
        self.seen = offset;
        (!std::mem::take(&mut self.follows)).then_some(offset)
    }

    pub fn follow(&mut self, offset: Pixels, cx: &mut App) {
        if self.editor.read(cx).scroll_offset().y == offset {
            return;
        }
        self.follows = true;
        self.editor.update(cx, |editor, cx| {
            let x = editor.scroll_offset().x;
            editor.set_scroll_offset(gpui_kit::point(x, offset), cx);
        });
    }

    pub fn offset_of(&self, row: usize, cx: &App) -> Pixels {
        self.editor.read(cx).line_height().unwrap_or(px(20.)) * -(row as f32)
    }

    /// Puts the cursor on a line, with a row at the top.
    pub fn go_to(&mut self, line: usize, row: usize, cx: &mut App) {
        let offset = self.offset_of(row, cx);
        self.editor.update(cx, |editor, cx| {
            let line = line.min(editor.text().lines_len().saturating_sub(1));
            let start = editor.text().line_start_offset(line);
            editor.set_selected_range(start..start, cx);
        });
        self.follow(offset, cx);
    }

    /// Changes only the part of the text that is different, so that undoing brings it back and the
    /// rest stays where it is.
    pub fn write(&self, text: &str, window: &mut Window, cx: &mut App) {
        let old = self.editor.read(cx).value();
        let same = |(old, new): &(char, char)| old == new;
        let prefix: usize =
            old.chars().zip(text.chars()).take_while(same).map(|(it, _)| it.len_utf8()).sum();
        let (old_rest, new_rest) = (&old[prefix..], &text[prefix..]);
        let suffix: usize = old_rest
            .chars()
            .rev()
            .zip(new_rest.chars().rev())
            .take_while(same)
            .map(|(it, _)| it.len_utf8())
            .sum();
        let range = prefix..old.len() - suffix;
        let new = new_rest[..new_rest.len() - suffix].to_owned();
        if range.is_empty() && new.is_empty() {
            return;
        }
        self.editor.update(cx, |editor, cx| {
            editor.set_selected_range(range, cx);
            editor.replace(new, window, cx);
        });
    }

    /// Where some lines are in the window; an empty range is where they would be.
    pub fn top_of(&self, lines: &Range<usize>, height: usize, cx: &App) -> Option<Pixels> {
        let editor = self.editor.read(cx);
        if !lines.is_empty() {
            return editor.row_bounds(lines.start).map(|row| row.top());
        }
        match lines.start.checked_sub(1) {
            Some(before) => editor.row_bounds(before).map(|row| row.bottom()),
            None => {
                let first = editor.row_bounds(0)?;
                Some(first.top() - editor.line_height()? * height as f32)
            }
        }
    }

    /// Where the lines are, to know whether what goes over them has to be drawn again.
    pub fn rows(&self, cx: &App) -> Option<(usize, Bounds<Pixels>)> {
        let editor = self.editor.read(cx);
        let first = editor.visible_row_range()?.start;
        Some((first, editor.row_bounds(first)?))
    }
}

pub(super) fn region_height(region: &Region) -> usize {
    height(region)
}
