//! External services wired into the UI: the debugger (DAP) and the C# service (LSP).

pub mod bookmarks;
pub mod data;
pub mod debugger;
pub mod diagnostics;
pub mod language;
pub mod snippets;

use gpui_kit::{
    App, Entity,
    component::input::{EditorState, RopeExt as _},
};

/// Inserts text at the cursor and says where the cursor goes: `edit` gets the text and the cursor
/// and returns both, or `None` to change nothing.
///
/// For when an editor changes in answer to a key, where there is no window at hand.
fn edit_at_cursor(
    editor: &Entity<EditorState>,
    cx: &mut App,
    edit: impl FnOnce(&str, usize) -> Option<(String, usize)>,
) {
    let (text, cursor) = {
        let editor = editor.read(cx);
        (editor.text().to_string(), editor.cursor())
    };
    let Some((insert, target)) = edit(&text, cursor) else { return };
    // The window that holds the editor: the active one first, but tests run several apps
    // at once and the active window may belong to another.
    let windows = cx.active_window().into_iter().chain(cx.windows());
    for window in windows.collect::<Vec<_>>() {
        let insert = insert.clone();
        let done = window.update(cx, |_, window, cx| {
            editor.update(cx, |editor, cx| {
                if !insert.is_empty() {
                    let position = editor.text().offset_to_position(cursor);
                    let range = lsp_types::Range::new(position, position);
                    let edit = lsp_types::TextEdit { range, new_text: insert };
                    editor.apply_lsp_edits(&vec![edit], window, cx);
                }
                if editor.cursor() != target {
                    let position = editor.text().offset_to_position(target);
                    editor.set_cursor_position(position, window, cx);
                }
            });
        });
        if done.is_ok() {
            return;
        }
    }
}
