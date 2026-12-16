//! Trocas de texto por posição, como o servidor de linguagem as descreve.

use std::{collections::HashMap, fs, ops::Range, path::PathBuf};

use crate::editing::{
    document::decode_text,
    search::{FileMatches, LineMatch, SearchResults},
};

/// Linha e coluna a partir de 0, com a coluna em unidades UTF-16.
pub type Position = (u32, u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionEdit {
    pub range: Range<Position>,
    pub new_text: String,
}

/// Posição em bytes. Passar do fim da linha ou do texto para no fim.
pub fn offset_of(text: &str, (line, column): Position) -> usize {
    let start = match line {
        0 => 0,
        _ => match text.match_indices('\n').nth(line as usize - 1) {
            Some((newline, _)) => newline + 1,
            None => return text.len(),
        },
    };
    let mut units = 0;
    for (at, char) in text[start..].char_indices() {
        if char == '\n' || units >= column {
            return start + at;
        }
        units += char.len_utf16() as u32;
    }
    text.len()
}

/// Converte para trocas em bytes.
pub fn to_byte_edits(text: &str, edits: &[PositionEdit]) -> Vec<(Range<usize>, String)> {
    edits
        .iter()
        .map(|edit| {
            let start = offset_of(text, edit.range.start);
            let end = offset_of(text, edit.range.end).max(start);
            (start..end, edit.new_text.clone())
        })
        .collect()
}

pub fn apply(text: &str, edits: &[PositionEdit]) -> String {
    let mut edits = to_byte_edits(text, edits);
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut result = text.to_owned();
    for (range, new_text) in edits {
        result.replace_range(range, &new_text);
    }
    result
}

/// Mostra uma lista de lugares do código como resultado de busca, com o texto de cada linha.
pub fn describe_locations(
    locations: &[(PathBuf, Range<Position>)],
    unsaved: &HashMap<PathBuf, String>,
) -> SearchResults {
    let mut files: Vec<FileMatches> = Vec::new();
    let mut texts: HashMap<&PathBuf, String> = HashMap::new();
    for (path, range) in locations {
        let text = texts.entry(path).or_insert_with(|| match unsaved.get(path) {
            Some(text) => text.clone(),
            None => fs::read(path).ok().and_then(|bytes| decode_text(&bytes)).unwrap_or_default(),
        });
        let line = text.lines().nth(range.start.0 as usize).unwrap_or_default();
        let start = offset_of(line, (0, range.start.1));
        let end = match range.start.0 == range.end.0 {
            true => offset_of(line, (0, range.end.1)).max(start),
            false => line.len(),
        };
        let indent = (line.len() - line.trim_start().len()).min(start);
        let found = LineMatch {
            line: range.start.0,
            column: line[..start].chars().count() as u32,
            text: line[indent..].to_owned(),
            highlight: start - indent..end - indent,
        };
        match files.iter_mut().find(|file| file.path == *path) {
            Some(file) => file.lines.push(found),
            None => files.push(FileMatches { path: path.clone(), lines: vec![found] }),
        }
    }
    SearchResults { matches: locations.len(), files, truncated: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(range: Range<Position>, new_text: &str) -> PositionEdit {
        PositionEdit { range, new_text: new_text.into() }
    }

    #[test]
    fn columns_count_utf16_units() {
        let text = "a😀b\nçd";
        assert_eq!(&text[offset_of(text, (0, 3))..], "b\nçd");
        assert_eq!(&text[offset_of(text, (1, 1))..], "d");
        assert_eq!(offset_of(text, (0, 99)), 6);
        assert_eq!(offset_of(text, (9, 0)), text.len());
    }

    #[test]
    fn edits_apply_regardless_of_order() {
        let edits =
            [edit((0, 0)..(0, 1), "xx"), edit((1, 0)..(1, 1), ""), edit((1, 2)..(1, 2), "!")];
        assert_eq!(apply("abc\ndef", &edits), "xxbc\ne!f");
        let reversed: Vec<_> = edits.into_iter().rev().collect();
        assert_eq!(apply("abc\ndef", &reversed), "xxbc\ne!f");
    }

    #[test]
    fn locations_show_the_unsaved_line() {
        let path = PathBuf::from("/nao/existe.cs");
        let unsaved = HashMap::from([(path.clone(), "\n    var lista = 1;\n".to_owned())]);
        let results = describe_locations(&[(path, (1, 8)..(1, 13))], &unsaved);
        let line = &results.files[0].lines[0];
        assert_eq!(&line.text[line.highlight.clone()], "lista");
        assert_eq!((line.line, line.column), (1, 8));
    }
}
