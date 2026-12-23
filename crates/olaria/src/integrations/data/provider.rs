//! Completions and hints of the data editors, and closing XML tags as they are typed.

use anyhow::Result;
use gpui_kit::{
    App, Entity, Task, Window,
    component::input::{CompletionProvider, EditorState, HoverProvider, Rope, RopeExt as _},
};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    Documentation, Hover, HoverContents, MarkupContent, MarkupKind, TextEdit,
};
use olaria_core::{
    language::data::{
        DataKind, Place, Segment, Slot, Suggestion, SuggestionKind, json, msbuild, xml, yaml,
    },
    support::fuzzy,
};

use super::DataSupport;

/// Items shown at most.
const MAX_ITEMS: usize = 200;

pub(super) struct DataProvider {
    pub(super) support: Entity<DataSupport>,
}

impl DataProvider {
    fn kind(&self, cx: &App) -> DataKind {
        self.support.read(cx).kind()
    }

    /// What can go at `offset`, and the range it replaces.
    fn suggestions(
        &self,
        text: &str,
        offset: usize,
        cx: &App,
    ) -> (Vec<Suggestion>, std::ops::Range<usize>) {
        let support = self.support.read(cx);
        match support.kind() {
            DataKind::Json { .. } | DataKind::Yaml => {
                let quote = matches!(support.kind(), DataKind::Json { .. });
                let place = match quote {
                    true => json::place_at(text, offset),
                    false => Some(yaml::place_at(text, offset)),
                };
                let (Some(place), Some(schema)) = (place, support.schema()) else {
                    return (Vec::new(), offset..offset);
                };
                let items = match place.slot {
                    Slot::Key => schema.properties(&place.path, &place.existing, quote),
                    Slot::Value => schema.values(&place.path, quote),
                };
                (items, place.replace)
            }
            DataKind::Xml { msbuild: true } => match xml::place_at(text, offset) {
                Some((place, range)) => (msbuild::complete(&place, &[]), range),
                None => (Vec::new(), offset..offset),
            },
            DataKind::Xml { msbuild: false } | DataKind::Markdown => (Vec::new(), offset..offset),
        }
    }
}

fn item_kind(kind: SuggestionKind) -> CompletionItemKind {
    match kind {
        SuggestionKind::Property => CompletionItemKind::PROPERTY,
        SuggestionKind::Value => CompletionItemKind::VALUE,
        SuggestionKind::Element => CompletionItemKind::CLASS,
        SuggestionKind::Attribute => CompletionItemKind::FIELD,
    }
}

/// The items that match what was typed, best first, replacing `range`.
fn items(
    suggestions: Vec<Suggestion>,
    typed: &str,
    range: lsp_types::Range,
) -> Vec<CompletionItem> {
    let mut scored: Vec<_> = suggestions
        .into_iter()
        .enumerate()
        .filter_map(|(ix, suggestion)| match typed.is_empty() {
            // Without anything typed, in the order of the schema.
            true => Some((-(ix as i32), suggestion)),
            false => fuzzy::score(typed, &suggestion.label).map(|score| (score, suggestion)),
        })
        .collect();
    scored.sort_by(|(a, _), (b, _)| b.cmp(a));
    scored
        .into_iter()
        .take(MAX_ITEMS)
        .map(|(_, suggestion)| CompletionItem {
            label: suggestion.label,
            kind: Some(item_kind(suggestion.kind)),
            detail: suggestion.detail,
            documentation: suggestion.documentation.map(Documentation::String),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                range,
                new_text: suggestion.insert,
            })),
            ..Default::default()
        })
        .collect()
}

impl CompletionProvider for DataProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let source = text.to_string();
        let (suggestions, replace) = self.suggestions(&source, offset, cx);
        let typed = source[replace.start..offset.max(replace.start)].trim_matches(['"', '\'', ' ']);
        let range = lsp_types::Range::new(
            text.offset_to_position(replace.start),
            text.offset_to_position(replace.end),
        );
        Task::ready(Ok(CompletionResponse::Array(items(suggestions, typed, range))))
    }

    fn is_completion_trigger(&self, offset: usize, new_text: &str, cx: &mut App) -> bool {
        let kind = self.kind(cx);
        if matches!(kind, DataKind::Xml { .. }) && matches!(new_text, ">" | "/") {
            let editor =
                self.support.read(cx).panel.upgrade().map(|panel| panel.read(cx).editor().clone());
            if let Some(editor) = editor {
                // After the editor finishes inserting the character.
                cx.defer(move |cx| close_tag(&editor, cx));
            }
            return false;
        }
        let _ = offset;
        let mut chars = new_text.chars();
        let Some(c) = chars.next().filter(|_| chars.next().is_none()) else { return false };
        match kind {
            DataKind::Json { .. } => c == '"' || c.is_alphanumeric(),
            DataKind::Yaml => c.is_alphanumeric() || c == ' ',
            DataKind::Xml { msbuild } => msbuild && (c == '<' || c == '"' || c.is_alphanumeric()),
            DataKind::Markdown => false,
        }
    }
}

/// `>` of an opening tag adds `</name>` after the cursor; `</` completes the open element.
fn close_tag(editor: &Entity<EditorState>, cx: &mut App) {
    let (text, cursor) = {
        let editor = editor.read(cx);
        (editor.text().to_string(), editor.cursor())
    };
    let (before, after) = text.split_at(cursor.min(text.len()));
    let (insert, keep_cursor) = if before.ends_with("</") {
        match xml::element_to_close(before) {
            Some(name) => (format!("{name}>"), false),
            None => return,
        }
    } else if let Some(name) = xml::tag_to_close(before, after) {
        (format!("</{name}>"), true)
    } else {
        return;
    };
    // The window that holds the editor: the active one first, but tests run several apps
    // at once and the active window may belong to another.
    let windows = cx.active_window().into_iter().chain(cx.windows());
    for window in windows.collect::<Vec<_>>() {
        let insert = insert.clone();
        let done = window.update(cx, |_, window, cx| {
            editor.update(cx, |editor, cx| {
                let position = editor.text().offset_to_position(cursor);
                let range = lsp_types::Range::new(position, position);
                editor.apply_lsp_edits(&vec![TextEdit { range, new_text: insert }], window, cx);
                if keep_cursor {
                    editor.set_cursor_position(position, window, cx);
                }
            });
        });
        if done.is_ok() {
            return;
        }
    }
}

impl HoverProvider for DataProvider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        let source = text.to_string();
        let support = self.support.read(cx);
        let description = match support.kind() {
            DataKind::Json { .. } | DataKind::Yaml => {
                let place = match support.kind() {
                    DataKind::Yaml => Some(yaml::place_at(&source, offset)),
                    _ => json::place_at(&source, offset),
                };
                place
                    .zip(support.schema())
                    .and_then(|(place, schema)| schema.description(&hover_path(&source, place)))
            }
            DataKind::Xml { msbuild: true } => {
                let word = olaria_core::language::data::word_at(&source, offset);
                msbuild::describe(&source[word]).map(str::to_owned)
            }
            _ => None,
        };
        Task::ready(Ok(description.map(|value| Hover {
            contents: HoverContents::Markup(MarkupContent { kind: MarkupKind::Markdown, value }),
            range: None,
        })))
    }
}

/// The path of what the pointer is on: a key adds itself to the path of its object.
fn hover_path(text: &str, place: Place) -> Vec<Segment> {
    let mut path = place.path;
    if place.slot == Slot::Key {
        let key = text[place.replace].trim_matches(['"', '\'']).to_owned();
        if !key.is_empty() {
            path.push(Segment::Key(key));
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_keep_the_schema_order_and_filter_by_what_was_typed() {
        let suggestion = |label: &str| Suggestion {
            label: label.into(),
            insert: format!("\"{label}\": "),
            kind: SuggestionKind::Property,
            detail: None,
            documentation: None,
        };
        let range = lsp_types::Range::default();
        let all = items(vec![suggestion("Logging"), suggestion("AllowedHosts")], "", range);
        assert_eq!(all[0].label, "Logging");
        let typed = items(vec![suggestion("Logging"), suggestion("AllowedHosts")], "all", range);
        assert_eq!(typed.len(), 1);
        assert_eq!(typed[0].label, "AllowedHosts");
    }
}
