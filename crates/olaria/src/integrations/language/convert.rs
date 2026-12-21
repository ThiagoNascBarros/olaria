//! Conversion between the language protocol and Olaria's types.

use std::path::Path;

use anyhow::Result;
use gpui_kit::component::input::{Rope, RopeExt as _};
use lsp_types::{CompletionItem, TextEdit, Uri, WorkspaceEdit};
use olaria_core::{
    editing::edits::PositionEdit,
    language::{
        csharp::{path_to_uri, uri_to_path},
        problem::{Problem, Severity},
    },
    protocol::rpc::{LspClient, RpcError},
    support::fuzzy,
};
use serde_json::{Value, json};

use super::{FileEdits, MAX_COMPLETIONS};

pub(super) fn request(
    client: &LspClient,
    method: &str,
    params: Value,
) -> impl Future<Output = Result<Value, RpcError>> + use<> {
    let (sender, receiver) = async_channel::bounded(1);
    client.request(method, params, move |result| {
        sender.try_send(result).ok();
    });
    async move { receiver.recv().await.unwrap_or(Err(RpcError::Closed)) }
}

pub(super) fn position_params(path: &Path, text: &Rope, offset: usize) -> Value {
    json!({
        "textDocument": {"uri": path_to_uri(path)},
        "position": utf16_position(text, offset),
    })
}

/// The editor counts columns in characters, and the server in UTF-16 units.
pub(super) fn utf16_position(text: &Rope, offset: usize) -> lsp_types::Position {
    let position = text.offset_to_position(offset);
    let line = text.slice_line(position.line as usize).to_string();
    let units = line.chars().take(position.character as usize).map(char::len_utf16).sum::<usize>();
    lsp_types::Position::new(position.line, units as u32)
}

/// The other way around: a server position to a byte offset of the editor's text.
pub(super) fn utf16_offset(text: &Rope, position: lsp_types::Position) -> usize {
    let row = (position.line as usize).min(text.lines_len().saturating_sub(1));
    let start = text.line_start_offset(row);
    let line = text.slice_line(row).to_string();
    let mut units = 0;
    let mut bytes = 0;
    for c in line.chars() {
        if units >= position.character as usize || c == '\n' {
            break;
        }
        units += c.len_utf16();
        bytes += c.len_utf8();
    }
    start + bytes
}

pub(super) fn to_problem(path: &Path, item: &lsp_types::Diagnostic) -> Problem {
    use lsp_types::{DiagnosticSeverity, NumberOrString};
    Problem {
        severity: match item.severity {
            Some(DiagnosticSeverity::ERROR) => Severity::Error,
            Some(DiagnosticSeverity::WARNING) => Severity::Warning,
            _ => Severity::Info,
        },
        code: match &item.code {
            Some(NumberOrString::String(code)) => code.clone(),
            Some(NumberOrString::Number(code)) => code.to_string(),
            None => String::new(),
        },
        message: item.message.clone(),
        path: path.to_path_buf(),
        position: (item.range.start.line, item.range.start.character),
    }
}

pub(super) fn to_position_edit(edit: TextEdit) -> PositionEdit {
    let (start, end) = (edit.range.start, edit.range.end);
    PositionEdit {
        range: (start.line, start.character)..(end.line, end.character),
        new_text: edit.new_text,
    }
}

/// Edits per file. A file that does not exist yet must be created with them.
///
/// Rejects what it cannot do in full: applying only part of it could delete code.
pub(super) fn file_edits(edit: WorkspaceEdit) -> Result<FileEdits> {
    use lsp_types::{DocumentChangeOperation, DocumentChanges, OneOf, ResourceOp};
    let mut files: FileEdits = Vec::new();
    let mut add = |uri: &Uri, edits: Vec<TextEdit>| {
        if let Some(path) = uri_to_path(uri.as_str()) {
            files.push((path, edits.into_iter().map(to_position_edit).collect()));
        }
    };
    for (uri, edits) in edit.changes.unwrap_or_default() {
        add(&uri, edits);
    }
    let documents = match edit.document_changes {
        Some(DocumentChanges::Edits(edits)) => edits,
        Some(DocumentChanges::Operations(operations)) => {
            let mut edits = Vec::new();
            for operation in operations {
                match operation {
                    DocumentChangeOperation::Edit(edit) => edits.push(edit),
                    DocumentChangeOperation::Op(ResourceOp::Create(_)) => {}
                    DocumentChangeOperation::Op(_) => {
                        anyhow::bail!(
                            "ela renomeia ou exclui arquivos, o que ainda não é possível"
                        );
                    }
                }
            }
            edits
        }
        None => Vec::new(),
    };
    for document in documents {
        let edits = document.edits.into_iter().map(|edit| match edit {
            OneOf::Left(edit) => edit,
            OneOf::Right(annotated) => annotated.text_edit,
        });
        add(&document.text_document.uri, edits.collect());
    }
    Ok(files)
}

/// Start of the word that ends at `offset`.
pub(super) fn word_start(text: &str, offset: usize) -> usize {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '@';
    offset
        - text[..offset]
            .chars()
            .rev()
            .take_while(|c| is_word(*c))
            .map(char::len_utf8)
            .sum::<usize>()
}

/// Filters by what was typed and gets each item ready for the editor to insert.
pub(super) fn prepare_completions(
    items: Vec<CompletionItem>,
    typed: &str,
    range: lsp_types::Range,
) -> Vec<CompletionItem> {
    let mut items: Vec<_> = if typed.is_empty() {
        let mut items = items;
        items.sort_by(|a, b| {
            let key = |item: &CompletionItem| item.sort_text.clone().unwrap_or(item.label.clone());
            key(a).cmp(&key(b))
        });
        items
    } else {
        let text = |item: &CompletionItem| item.label.len();
        let mut scored: Vec<_> = items
            .into_iter()
            .filter_map(|item| Some((fuzzy::score(typed, &item.label)?, item)))
            .collect();
        scored.sort_by(|(a, left), (b, right)| {
            b.cmp(a).then(text(left).cmp(&text(right))).then(left.label.cmp(&right.label))
        });
        scored.into_iter().map(|(_, item)| item).collect()
    };
    items.truncate(MAX_COMPLETIONS);
    for item in &mut items {
        // Without an explicit range, the editor would also replace the character that opened the list.
        if item.text_edit.is_none() {
            let new_text = item.insert_text.clone().unwrap_or_else(|| item.label.clone());
            item.text_edit = Some(TextEdit { range, new_text }.into());
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(items: &[&str], typed: &str) -> Vec<String> {
        let items = items
            .iter()
            .map(|label| CompletionItem { label: (*label).into(), ..Default::default() });
        let prepared = prepare_completions(items.collect(), typed, Default::default());
        assert!(prepared.iter().all(|item| item.text_edit.is_some()));
        prepared.into_iter().map(|item| item.label).collect()
    }

    #[test]
    fn completions_are_filtered_by_what_was_typed() {
        let items = ["AddRange", "Clear", "Add", "IndexOf"];
        assert_eq!(labels(&items, "add"), ["Add", "AddRange"]);
        assert_eq!(labels(&items, ""), ["Add", "AddRange", "Clear", "IndexOf"]);
    }

    #[test]
    fn word_start_stops_at_punctuation() {
        assert_eq!(word_start("lista.Ad", 8), 6);
        assert_eq!(word_start("lista.", 6), 6);
        assert_eq!(word_start("ação", "ação".len()), 0);
    }

    #[test]
    fn columns_are_sent_in_utf16() {
        let text = Rope::from("a\n😀b");
        assert_eq!(utf16_position(&text, text.len()), lsp_types::Position::new(1, 3));
        assert_eq!(utf16_offset(&text, lsp_types::Position::new(1, 2)), "a\n😀".len());
        assert_eq!(utf16_offset(&text, lsp_types::Position::new(0, 9)), 1);
    }
}
