//! One text in several editors: "Dividir" and "Nova Janela" show the same document twice.
//!
//! The GPUI Kit editor owns its text, so there is no shared buffer. Each edit of one editor is
//! applied to the other, keeping the other's cursor, selection and scroll where they were. An edit
//! that arrives at an editor whose text is already equal is the echo of a mirrored edit and stops
//! there, so the two never bounce back and forth.
//!
//! Undo stays per editor (each has its own history), as in Visual Studio's split windows.

use std::ops::Range;

use gpui_kit::{
    Context, Entity, Subscription, Window,
    component::input::{EditorState, InputEditsEvent, RopeExt as _},
};
use lsp_types::{Range as LspRange, TextEdit};

/// The replacement an editor made, as a byte range of the text before it and the new text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    pub range: Range<usize>,
    pub text: String,
}

/// What `event` changed, in order.
pub fn replacements(event: &InputEditsEvent) -> Vec<Replacement> {
    let replacement = |(edit, after): &(gpui_kit::component::input::InputEdit, _)| {
        let after: &gpui_kit::component::input::Rope = after;
        let text = after.slice(edit.start_byte..edit.new_end_byte).to_string();
        Replacement { range: edit.start_byte..edit.old_end_byte, text }
    };
    event.edits().iter().map(replacement).collect()
}

/// Where `offset` is after `range` was replaced by `inserted` bytes.
fn shift(offset: usize, range: &Range<usize>, inserted: usize) -> usize {
    if offset >= range.end {
        offset - range.len() + inserted
    } else if offset > range.start {
        range.start
    } else {
        offset
    }
}

/// Applies the edits of another editor to `target`, keeping its own cursor and scroll.
/// Falls back to copying the whole text if the two had drifted apart.
pub fn apply(
    target: &mut EditorState,
    edits: &[Replacement],
    source_text: &str,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let scroll = target.scroll_offset();
    let mut selection = target.selected_range();
    for edit in edits {
        if edit.range.end > target.text().len() {
            break;
        }
        let text = target.text();
        let range = LspRange::new(
            text.offset_to_position(edit.range.start),
            text.offset_to_position(edit.range.end),
        );
        target.apply_lsp_edits(&vec![TextEdit { range, new_text: edit.text.clone() }], window, cx);
        selection = shift(selection.start, &edit.range, edit.text.len())
            ..shift(selection.end, &edit.range, edit.text.len());
    }
    if *target.text() != *source_text {
        // The two had drifted apart; the source is the truth.
        target.set_value(source_text.to_owned(), window, cx);
    }
    let len = target.text().len();
    target.set_selected_range(selection.start.min(len)..selection.end.min(len), cx);
    target.set_scroll_offset(scroll, cx);
}

/// Keeps `b` showing the same text as `a`, in both directions.
pub fn link<T: 'static>(
    a: &Entity<EditorState>,
    b: &Entity<EditorState>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> [Subscription; 2] {
    [one_way(a, b, window, cx), one_way(b, a, window, cx)]
}

fn one_way<T: 'static>(
    from: &Entity<EditorState>,
    to: &Entity<EditorState>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Subscription {
    let to = to.downgrade();
    cx.subscribe_in(from, window, move |_, from, event: &InputEditsEvent, window, cx| {
        let Some(to) = to.upgrade() else { return };
        let source = from.read(cx).text().clone();
        if *to.read(cx).text() == source {
            // The echo of an edit this link made.
            return;
        }
        let edits = replacements(event);
        let source = source.to_string();
        to.update(cx, |to, cx| apply(to, &edits, &source, window, cx));
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_after_the_edit_moves_with_the_text() {
        let range = 4..6;
        assert_eq!(shift(10, &range, 5), 13);
        assert_eq!(shift(2, &range, 5), 2);
        assert_eq!(shift(5, &range, 5), 4);
        assert_eq!(shift(6, &range, 0), 4);
    }
}
