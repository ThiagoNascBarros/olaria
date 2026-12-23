//! Razor pages (OLARIA-046): what sets them apart from a `.cs`. The server is the same; it asks
//! the editor about the HTML of the page, and that is answered here.

use std::{cell::RefCell, path::Path, rc::Rc};

use gpui_kit::{App, Entity, component::input::EditorState};
use lsp_types::{CompletionItem, CompletionTextEdit, InlayHintKind, InsertTextFormat};
use olaria_core::language::{
    options::InlayHintOptions,
    razor::{self, HtmlDocuments, element_to_close, tag_to_close},
    semantic::Legend,
};
use serde_json::Value;

use crate::integrations::edit_at_cursor;

/// Where the cursor goes in an item of the server.
const CURSOR: &str = "$0";

#[derive(Default)]
pub(super) struct Razor {
    html: HtmlDocuments,
    /// The names of the colors, which the server registers after it starts.
    pub(super) legend: Option<Legend>,
}

impl Razor {
    /// Answers what the server asks about a page. `None` when it is not about Razor.
    pub(super) fn answer(&mut self, method: &str, params: &Value) -> Option<Value> {
        if method == "client/registerCapability" {
            self.legend = Some(Legend::from_razor_registration(params)?);
            return Some(Value::Null);
        }
        self.html.answer(method, params)
    }

    pub(super) fn close(&mut self, path: &Path) {
        self.html.close(path);
    }
}

/// The items of the last list that leave the cursor inside what they insert, as `href="|"`: the
/// text and how many bytes come after the cursor.
#[derive(Clone, Default)]
pub(super) struct Holes(Rc<RefCell<Vec<(String, usize)>>>);

impl Holes {
    /// Takes the cursor marks out of the items. Those with more places to fill are left out: the
    /// same item without them is also in the list.
    pub(super) fn take_from(&self, items: &mut Vec<CompletionItem>) {
        let mut holes = Vec::new();
        items.retain_mut(|item| {
            if item.insert_text_format != Some(InsertTextFormat::SNIPPET) {
                return true;
            }
            item.insert_text_format = None;
            let text = match &mut item.text_edit {
                Some(CompletionTextEdit::Edit(edit)) => &mut edit.new_text,
                Some(CompletionTextEdit::InsertAndReplace(edit)) => &mut edit.new_text,
                None => item.insert_text.get_or_insert_with(|| item.label.clone()),
            };
            if let Some(at) = text.find(CURSOR) {
                text.replace_range(at..at + CURSOR.len(), "");
                if at < text.len() {
                    holes.push((text.clone(), text.len() - at));
                }
            }
            !text.contains('$')
        });
        self.0.replace(holes);
    }

    /// After an edit: how far back the cursor goes, if the edit was one of the items.
    pub(super) fn after_edit(&self, sent: &str, text: &str, cursor: usize) -> Option<usize> {
        let before = text.get(..cursor)?;
        let back = self.0.borrow().iter().find_map(|(inserted, back)| {
            // The key that opened the list was already sent, so typing the text by hand, which
            // grows one letter at a time, is not taken for an item.
            let grew = text.len() > sent.len() + 1;
            (grew && before.ends_with(inserted.as_str())).then_some(*back)
        });
        if back.is_some() {
            self.0.take();
        }
        back
    }
}

/// Moves the cursor of a chosen item to between its quotes.
pub(super) fn move_back(editor: Entity<EditorState>, back: usize, cx: &mut App) {
    cx.defer(move |cx| {
        edit_at_cursor(&editor, cx, |text, cursor| {
            text.get(..cursor)?;
            Some((String::new(), cursor.checked_sub(back)?))
        });
    });
}

/// `>` adds the closing tag after the cursor, and `</` completes the open element.
pub(super) fn close_tag(editor: Entity<EditorState>, cx: &mut App) {
    // After the editor finishes inserting the character.
    cx.defer(move |cx| {
        edit_at_cursor(&editor, cx, |text, cursor| {
            let (before, after) = text.split_at_checked(cursor)?;
            if before.ends_with("</") {
                let insert = format!("{}>", element_to_close(before)?);
                let end = cursor + insert.len();
                return Some((insert, end));
            }
            Some((format!("</{}>", tag_to_close(before, after)?), cursor))
        });
    });
}

/// Whether typing `c` in a page opens the completions. A space only counts inside a tag, which
/// [`wants_completion`] checks with the text at hand.
pub(super) fn is_trigger(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '<' | '@' | ' ' | ':' | '-' | '"')
}

/// Whether the character before the cursor asks for a list there.
pub(super) fn wants_completion(text: &str, offset: usize) -> bool {
    let before = &text[..offset];
    match before.chars().next_back() {
        Some(' ' | '-' | ':') => razor::name_start(text, offset).is_some(),
        Some(_) => true,
        None => false,
    }
}

/// Whether a hint shows in a page. There the server sends all of them, whatever the options say.
/// `column` is where it goes, in bytes of its `line`.
pub(super) fn shows_hint(
    kind: Option<InlayHintKind>,
    line: &str,
    column: usize,
    options: &InlayHintOptions,
) -> bool {
    if kind == Some(InlayHintKind::TYPE) {
        return options.variable_types
            || options.lambda_parameter_types
            || options.implicit_object_creation
            || options.collection_expressions;
    }
    // The route of `@page` is not an argument to who reads it.
    if line.trim_start().starts_with("@page") {
        return false;
    }
    let argument = line.get(column..).unwrap_or_default();
    let is_literal = argument
        .starts_with(|c: char| c.is_ascii_digit() || matches!(c, '"' | '\'' | '-'))
        || ["true", "false", "null", "$\"", "@\""].iter().any(|word| argument.starts_with(word));
    if is_literal { options.literal_parameters } else { options.other_parameters }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_follow_the_options() {
        let mut options = InlayHintOptions::default();
        let line = "    Somar(12, total)";
        let shows = |kind, line: &str, at: &str, options: &InlayHintOptions| {
            shows_hint(Some(kind), line, line.find(at).unwrap(), options)
        };
        assert!(shows(InlayHintKind::PARAMETER, line, "12", &options));
        assert!(!shows(InlayHintKind::PARAMETER, line, "total", &options));
        assert!(!shows(InlayHintKind::TYPE, line, "total", &options));
        assert!(!shows(InlayHintKind::PARAMETER, "@page \"/\"", "\"", &options));
        options.variable_types = true;
        assert!(shows(InlayHintKind::TYPE, line, "total", &options));
    }

    fn snippet(text: &str) -> CompletionItem {
        CompletionItem {
            label: "item".into(),
            insert_text: Some(text.into()),
            insert_text_format: Some(InsertTextFormat::SNIPPET),
            ..Default::default()
        }
    }

    #[test]
    fn items_leave_the_cursor_between_the_quotes_once() {
        let holes = Holes::default();
        let mut items = vec![snippet("href=\"$0\""), snippet("Grid A=\"$1\""), snippet("div")];
        holes.take_from(&mut items);
        let texts: Vec<_> = items.iter().filter_map(|item| item.insert_text.as_deref()).collect();
        assert_eq!(texts, ["href=\"\"", "div"]);
        assert_eq!(holes.after_edit("<a h", "<a href=\"\"", 10), Some(1));
        assert_eq!(holes.after_edit("<a h", "<a href=\"\"", 10), None);
    }

    #[test]
    fn typing_the_same_text_keeps_the_cursor() {
        let holes = Holes::default();
        holes.take_from(&mut vec![snippet("href=\"$0\"")]);
        assert_eq!(holes.after_edit("<a href=\"", "<a href=\"\"", 10), None);
        assert_eq!(holes.after_edit("<a h", "<a hr", 5), None);
    }

    #[test]
    fn spaces_open_the_list_only_inside_tags() {
        let wants = |text: &str| wants_completion(text, text.len());
        assert!(wants("<input ") && wants("<") && wants("@") && wants("<input asp-"));
        assert!(!wants("texto ") && !wants("@code { int ") && !wants("a -"));
    }
}
