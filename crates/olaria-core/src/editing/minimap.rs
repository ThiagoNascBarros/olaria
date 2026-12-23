//! The miniature of the code in the map mode of the scrollbar (OLARIA-035).
//!
//! As in Visual Studio, the map draws no letters: each line becomes blocks, one per word, with
//! the color of its kind. That is cheap to draw for every line of a long file.

/// Columns past this one are left out of the map.
pub const MAX_COLUMNS: usize = 120;
const TAB: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Keyword,
    /// A name that starts with a capital letter, usually a type.
    Type,
    Comment,
    String,
    Number,
    Text,
}

/// A block of the map: columns `start..start + len` of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub len: usize,
    pub kind: TokenKind,
}

const KEYWORDS: &[&str] = &[
    "abstract",
    "as",
    "async",
    "await",
    "base",
    "bool",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "decimal",
    "default",
    "delegate",
    "do",
    "double",
    "else",
    "enum",
    "event",
    "false",
    "finally",
    "float",
    "for",
    "foreach",
    "get",
    "if",
    "in",
    "init",
    "int",
    "interface",
    "internal",
    "is",
    "long",
    "namespace",
    "new",
    "null",
    "object",
    "out",
    "override",
    "params",
    "private",
    "protected",
    "public",
    "readonly",
    "record",
    "ref",
    "return",
    "sealed",
    "set",
    "static",
    "string",
    "struct",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "using",
    "var",
    "virtual",
    "void",
    "while",
    "yield",
];

/// The blocks of every line. `csharp` tells the words apart; other files get plain blocks.
pub fn spans(text: &str, csharp: bool) -> Vec<Vec<Span>> {
    let mut in_comment = false;
    text.split('\n').map(|line| line_spans(line, csharp, &mut in_comment)).collect()
}

fn line_spans(line: &str, csharp: bool, in_comment: &mut bool) -> Vec<Span> {
    let chars: Vec<char> = line.trim_end_matches('\r').chars().collect();
    let mut spans = Vec::new();
    let (mut index, mut column) = (0, 0);
    let push = |start: usize, end: usize, kind: TokenKind, spans: &mut Vec<Span>| {
        let end = end.min(MAX_COLUMNS);
        if start < end {
            spans.push(Span { start, len: end - start, kind });
        }
    };
    while index < chars.len() && column < MAX_COLUMNS {
        let c = chars[index];
        if *in_comment {
            let start = column;
            while index < chars.len()
                && !(chars[index] == '*' && chars.get(index + 1) == Some(&'/'))
            {
                column += width(chars[index]);
                index += 1;
            }
            if index < chars.len() {
                *in_comment = false;
                index += 2;
                column += 2;
            }
            push_words(&chars, start, column, TokenKind::Comment, &mut spans);
            continue;
        }
        if c.is_whitespace() {
            column += width(c);
            index += 1;
            continue;
        }
        let start = column;
        let kind = if csharp && c == '/' && chars.get(index + 1) == Some(&'/') {
            let rest: usize = chars[index..].iter().map(|&c| width(c)).sum();
            column += rest;
            index = chars.len();
            push_words(&chars, start, column, TokenKind::Comment, &mut spans);
            continue;
        } else if csharp && c == '/' && chars.get(index + 1) == Some(&'*') {
            *in_comment = true;
            index += 2;
            column += 2;
            push(start, column, TokenKind::Comment, &mut spans);
            continue;
        } else if csharp && c == '"' {
            index += 1;
            column += 1;
            while index < chars.len() && chars[index] != '"' {
                if chars[index] == '\\' {
                    index += 1;
                    column += 1;
                }
                column += chars.get(index).map_or(0, |&c| width(c));
                index += 1;
            }
            index += 1;
            column += 1;
            TokenKind::String
        } else if c.is_alphanumeric() || c == '_' {
            let word_start = index;
            while index < chars.len() && (chars[index].is_alphanumeric() || chars[index] == '_') {
                index += 1;
                column += 1;
            }
            let word: String = chars[word_start..index].iter().collect();
            match () {
                _ if !csharp => TokenKind::Text,
                _ if c.is_ascii_digit() => TokenKind::Number,
                _ if KEYWORDS.contains(&word.as_str()) => TokenKind::Keyword,
                _ if c.is_uppercase() => TokenKind::Type,
                _ => TokenKind::Text,
            }
        } else {
            // Punctuation joins the block next to it, like in Visual Studio's map.
            index += 1;
            column += 1;
            TokenKind::Text
        };
        push(start, column, kind, &mut spans);
    }
    merge(spans)
}

/// A comment's words, without the spaces between them.
fn push_words(chars: &[char], start: usize, end: usize, kind: TokenKind, spans: &mut Vec<Span>) {
    let mut column = 0;
    let mut word: Option<usize> = None;
    for &c in chars {
        if column >= end.min(MAX_COLUMNS) {
            break;
        }
        if column >= start {
            match (c.is_whitespace(), word) {
                (false, None) => word = Some(column),
                (true, Some(begin)) => {
                    spans.push(Span { start: begin, len: column - begin, kind });
                    word = None;
                }
                _ => {}
            }
        }
        column += width(c);
    }
    if let Some(begin) = word {
        let end = column.min(end).min(MAX_COLUMNS);
        if begin < end {
            spans.push(Span { start: begin, len: end - begin, kind });
        }
    }
}

/// Touching blocks of the same kind become one.
fn merge(spans: Vec<Span>) -> Vec<Span> {
    let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        match merged.last_mut() {
            Some(last) if last.kind == span.kind && last.start + last.len == span.start => {
                last.len += span.len;
            }
            _ => merged.push(span),
        }
    }
    merged
}

fn width(c: char) -> usize {
    if c == '\t' { TAB } else { 1 }
}

/// The line drawn on each of `rows` rows of the map when the file has `lines` lines: every
/// line while they fit, otherwise lines picked at even steps.
pub fn row_line(row: usize, rows: usize, lines: usize) -> usize {
    if lines <= rows || rows == 0 {
        return row;
    }
    row * lines / rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(line: &str) -> Vec<(usize, usize, TokenKind)> {
        spans(line, true)[0].iter().map(|span| (span.start, span.len, span.kind)).collect()
    }

    #[test]
    fn words_become_blocks_by_kind() {
        assert_eq!(
            kinds("    public void Salvar(int total) // ok"),
            [
                (4, 6, TokenKind::Keyword),
                (11, 4, TokenKind::Keyword),
                (16, 6, TokenKind::Type),
                (22, 1, TokenKind::Text),
                (23, 3, TokenKind::Keyword),
                (27, 6, TokenKind::Text),
                (34, 2, TokenKind::Comment),
                (37, 2, TokenKind::Comment),
            ]
        );
    }

    #[test]
    fn strings_numbers_and_tabs() {
        assert_eq!(
            kinds("\tx = \"a \\\" b\" + 42;"),
            [
                (4, 1, TokenKind::Text),
                (6, 1, TokenKind::Text),
                (8, 8, TokenKind::String),
                (17, 1, TokenKind::Text),
                (19, 2, TokenKind::Number),
                (21, 1, TokenKind::Text),
            ]
        );
    }

    #[test]
    fn block_comments_cross_lines() {
        let all = spans("a /* um\ndois */ b", true);
        assert_eq!(all[0].last().map(|span| span.kind), Some(TokenKind::Comment));
        assert_eq!(all[1][0], Span { start: 0, len: 4, kind: TokenKind::Comment });
        assert_eq!(all[1].last().map(|span| span.kind), Some(TokenKind::Text));
    }

    #[test]
    fn long_lines_stop_at_the_last_column() {
        let line = "x".repeat(500);
        assert_eq!(
            spans(&line, false)[0],
            [Span { start: 0, len: MAX_COLUMNS, kind: TokenKind::Text }]
        );
    }

    #[test]
    fn long_files_are_sampled() {
        assert_eq!(row_line(10, 100, 50), 10);
        assert_eq!(row_line(0, 100, 20_000), 0);
        assert_eq!(row_line(50, 100, 20_000), 10_000);
        assert_eq!(row_line(99, 100, 20_000), 19_800);
    }
}
