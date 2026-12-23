//! The Task List: `TODO`, `HACK` and the other tokens of comments, and merge conflict markers.
//!
//! A token counts only inside a comment, at the start of its text, followed by `:`, a space or
//! the end, without telling upper and lower case apart, as in Visual Studio. Strings are skipped,
//! so `"TODO"` in code is not a task.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::editing::comments::CommentStyle;

/// The token of merge conflict markers; it cannot be removed from the options.
pub const MERGE_CONFLICT: &str = "UnresolvedMergeConflict";

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Priority {
    Low,
    #[default]
    Normal,
    High,
}

impl Priority {
    pub const ALL: [Self; 3] = [Self::Low, Self::Normal, Self::High];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Baixa",
            Self::Normal => "Normal",
            Self::High => "Alta",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskToken {
    pub name: String,
    pub priority: Priority,
}

impl TaskToken {
    pub fn new(name: &str, priority: Priority) -> Self {
        Self { name: name.to_owned(), priority }
    }
}

/// Visual Studio's tokens.
pub fn default_tokens() -> Vec<TaskToken> {
    vec![
        TaskToken::new("HACK", Priority::Normal),
        TaskToken::new("TODO", Priority::Normal),
        TaskToken::new("UNDONE", Priority::Normal),
        TaskToken::new(MERGE_CONFLICT, Priority::High),
    ]
}

/// Whether a name can be a token: letters, digits and `_`, not repeated (ignoring case).
pub fn validate_token(name: &str, tokens: &[TaskToken]) -> Result<(), &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Digite um nome.");
    }
    if !name.chars().all(|char| char.is_alphanumeric() || char == '_') {
        return Err("Use só letras, números e _.");
    }
    if tokens.iter().any(|token| token.name.eq_ignore_ascii_case(name)) {
        return Err("Esse token já existe.");
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskItem {
    pub token: String,
    pub priority: Priority,
    /// The comment from the token on, like "TODO: validar estoque".
    pub text: String,
    pub path: PathBuf,
    /// Starting at 0.
    pub line: u32,
    pub column: u32,
}

/// One line of a comment's text: where it starts and what it says.
struct CommentLine<'a> {
    line: u32,
    column: u32,
    text: &'a str,
}

/// The tasks of a file. Files with no known comment style only give merge conflicts.
pub fn scan(path: &Path, text: &str, tokens: &[TaskToken]) -> Vec<TaskItem> {
    let mut items = Vec::new();
    if let Some(style) = CommentStyle::for_path(path) {
        for comment in comment_lines(text, &style, is_csharp_like(path)) {
            if let Some(item) = task_in(&comment, path, tokens) {
                items.push(item);
            }
        }
    }
    if let Some(token) = tokens.iter().find(|token| token.name == MERGE_CONFLICT) {
        items.extend(merge_conflicts(path, text, token.priority));
    }
    items.sort_by_key(|item| (item.line, item.column));
    items
}

/// Files bigger than this are not scanned, as in the search.
const MAX_FILE_SIZE: u64 = 10 * 1024 * 1024;

/// The tasks of a file on disk; binary and very large files have none.
pub fn scan_file(path: &Path, tokens: &[TaskToken]) -> Vec<TaskItem> {
    let too_big = std::fs::metadata(path).map_or(true, |meta| meta.len() > MAX_FILE_SIZE);
    if too_big {
        return Vec::new();
    }
    let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
    match crate::editing::document::decode_text(&bytes) {
        Some(text) => scan(path, &text, tokens),
        None => Vec::new(),
    }
}

/// C#, Razor and the JavaScript family have `@"…"` and `'c'` literals.
fn is_csharp_like(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "cs" | "csx" | "razor" | "cshtml" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx"
    )
}

fn task_in(comment: &CommentLine, path: &Path, tokens: &[TaskToken]) -> Option<TaskItem> {
    // Doc comments (`///`, `/**`), `!` and `*` at the start of the lines of a block.
    let trimmed = comment.text.trim_start().trim_start_matches(['/', '*', '!', '#', '-', '<']);
    let trimmed = trimmed.trim_start();
    let offset = comment.text.len() - trimmed.len();
    let token = tokens.iter().filter(|token| token.name != MERGE_CONFLICT).find(|token| {
        let name = token.name.as_str();
        trimmed.len() >= name.len()
            && trimmed.is_char_boundary(name.len())
            && trimmed[..name.len()].eq_ignore_ascii_case(name)
            && trimmed[name.len()..]
                .chars()
                .next()
                .is_none_or(|next| next == ':' || next.is_whitespace())
    })?;
    let text = trimmed.trim_end();
    let text = text.strip_suffix("*/").or_else(|| text.strip_suffix("-->")).unwrap_or(text);
    Some(TaskItem {
        token: token.name.clone(),
        priority: token.priority,
        text: text.trim_end().to_owned(),
        path: path.to_path_buf(),
        line: comment.line,
        column: comment.column + offset as u32,
    })
}

/// `<<<<<<<`, `=======` and `>>>>>>>` at the start of a line, the middle one only inside a
/// conflict (a line of `=` is also a Markdown title underline).
fn merge_conflicts(path: &Path, text: &str, priority: Priority) -> Vec<TaskItem> {
    let marker = |line: &str, prefix: &str| {
        line.strip_prefix(prefix).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    };
    let mut inside = false;
    let mut items = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        let line = line.trim_end_matches('\r');
        let found = match () {
            _ if marker(line, "<<<<<<<") => {
                inside = true;
                true
            }
            _ if inside && marker(line, "=======") => true,
            _ if inside && marker(line, ">>>>>>>") => {
                inside = false;
                true
            }
            _ => false,
        };
        if found {
            items.push(TaskItem {
                token: MERGE_CONFLICT.to_owned(),
                priority,
                text: line.trim_end().to_owned(),
                path: path.to_path_buf(),
                line: index as u32,
                column: 0,
            });
        }
    }
    items
}

/// The lines of every comment in the text, skipping strings.
fn comment_lines<'a>(text: &'a str, style: &CommentStyle, csharp: bool) -> Vec<CommentLine<'a>> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let (mut at, mut line, mut line_start) = (0, 0u32, 0);
    let starts = |at: usize, marker: &str| bytes[at..].starts_with(marker.as_bytes());
    let quotes: &[u8] = match (style.line, style.block) {
        // XML and HTML: quotes outside tags are text, so they are not strings.
        (None, Some(("<!--", _))) => b"",
        (Some("#"), _) => b"\"'",
        (Some("--"), _) => b"'",
        _ if csharp => b"\"'`",
        _ => b"\"'",
    };
    while at < bytes.len() {
        let byte = bytes[at];
        if byte == b'\n' {
            line += 1;
            at += 1;
            line_start = at;
            continue;
        }
        if let Some(marker) = style.line.filter(|marker| starts(at, marker)) {
            let end = text[at..].find('\n').map_or(text.len(), |end| at + end);
            let body = &text[at + marker.len()..end];
            let column = (at + marker.len() - line_start) as u32;
            lines.push(CommentLine { line, column, text: body.trim_end_matches('\r') });
            at = end;
            continue;
        }
        if let Some((open, close)) = style.block.filter(|(open, _)| starts(at, open)) {
            let body_start = at + open.len();
            let end = text[body_start..].find(close).map_or(text.len(), |end| body_start + end);
            let mut start = body_start;
            for (index, part) in text[body_start..end].split('\n').enumerate() {
                let column = match index {
                    0 => (start - line_start) as u32,
                    _ => 0,
                };
                if index > 0 {
                    line += 1;
                    line_start = start;
                }
                lines.push(CommentLine { line, column, text: part.trim_end_matches('\r') });
                start += part.len() + 1;
            }
            at = (end + close.len()).min(text.len());
            continue;
        }
        if csharp && byte == b'@' && bytes.get(at + 1) == Some(&b'"') {
            at = skip_verbatim(bytes, at + 2, &mut line, &mut line_start);
            continue;
        }
        if quotes.contains(&byte) {
            if csharp && byte == b'"' && starts(at, "\"\"\"") {
                at = skip_raw(text, at, &mut line, &mut line_start);
                continue;
            }
            at = skip_string(bytes, at + 1, byte);
            continue;
        }
        at += 1;
    }
    lines
}

/// After the opening quote of an ordinary string: up to after the closing one, or the end of
/// the line (an unfinished string does not hide the rest of the file).
fn skip_string(bytes: &[u8], mut at: usize, quote: u8) -> usize {
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'\n' if quote != b'`' => return at,
            byte if byte == quote => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// `@"…"`, where `""` is a quote and lines can break.
fn skip_verbatim(bytes: &[u8], mut at: usize, line: &mut u32, line_start: &mut usize) -> usize {
    while at < bytes.len() {
        match bytes[at] {
            b'"' if bytes.get(at + 1) == Some(&b'"') => at += 2,
            b'"' => return at + 1,
            b'\n' => {
                *line += 1;
                at += 1;
                *line_start = at;
            }
            _ => at += 1,
        }
    }
    bytes.len()
}

/// C# 11 raw strings: `"""…"""`, closed by as many quotes as opened them.
fn skip_raw(text: &str, at: usize, line: &mut u32, line_start: &mut usize) -> usize {
    let count = text[at..].bytes().take_while(|byte| *byte == b'"').count();
    let close = "\"".repeat(count);
    let body = at + count;
    let end = text[body..].find(&close).map_or(text.len(), |end| body + end + count);
    for (index, byte) in text.as_bytes()[body..end.min(text.len())].iter().enumerate() {
        if *byte == b'\n' {
            *line += 1;
            *line_start = body + index + 1;
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tasks(name: &str, text: &str) -> Vec<(String, u32, String)> {
        let items = scan(Path::new(name), text, &default_tokens());
        items.into_iter().map(|item| (item.token, item.line, item.text)).collect()
    }

    fn task(token: &str, line: u32, text: &str) -> (String, u32, String) {
        (token.to_owned(), line, text.to_owned())
    }

    #[test]
    fn finds_tokens_only_in_comments() {
        let code = "// TODO: validar estoque\nvar a = \"TODO: não é tarefa\"; // hack contorno\n\
                    var todo = 1; // TODOS os itens\n/// <summary>UNDONE</summary>\n";
        assert_eq!(
            tasks("Pedido.cs", code),
            [task("TODO", 0, "TODO: validar estoque"), task("HACK", 1, "hack contorno")]
        );
    }

    #[test]
    fn block_comments_give_one_item_per_line_with_a_token() {
        let code = "int a; /* TODO primeiro\n * HACK: segundo */ int b;\n/*\nnada */";
        let found = scan(Path::new("a.cs"), code, &default_tokens());
        let lines: Vec<_> =
            found.iter().map(|item| (item.line, item.column, item.text.as_str())).collect();
        assert_eq!(lines, [(0, 10, "TODO primeiro"), (1, 3, "HACK: segundo")]);
    }

    #[test]
    fn verbatim_raw_and_char_literals_are_skipped() {
        let code = "var a = @\"linha\n// TODO não\";\nvar b = \"\"\"\n// HACK não\n\"\"\";\nvar c = '\"'; // TODO sim";
        assert_eq!(tasks("a.cs", code), [task("TODO", 5, "TODO sim")]);
    }

    #[test]
    fn other_languages_use_their_markers() {
        assert_eq!(tasks("ci.yml", "a: '# TODO não'\n# TODO: sim"), [task("TODO", 1, "TODO: sim")]);
        assert_eq!(
            tasks("App.csproj", "<!-- HACK: versão fixa -->\n<A>TODO</A>"),
            [task("HACK", 0, "HACK: versão fixa")]
        );
        assert_eq!(tasks("q.sql", "select 1 -- todo: índice"), [task("TODO", 0, "todo: índice")]);
        assert!(tasks("notas.txt", "// TODO não é código").is_empty());
    }

    #[test]
    fn merge_conflict_markers_are_high_priority_anywhere() {
        let text = "Título\n=======\n<<<<<<< HEAD\nnosso\n=======\ndeles\n>>>>>>> outra\n";
        let found = scan(Path::new("notas.txt"), text, &default_tokens());
        let lines: Vec<_> = found.iter().map(|item| (item.line, item.priority)).collect();
        assert_eq!(lines, [(2, Priority::High), (4, Priority::High), (6, Priority::High)]);
        assert_eq!(found[0].text, "<<<<<<< HEAD");
    }

    #[test]
    fn custom_tokens_and_their_priority() {
        let mut tokens = default_tokens();
        tokens.push(TaskToken::new("REVISAR", Priority::High));
        let found = scan(Path::new("a.ts"), "// revisar: nomes\n", &tokens);
        assert_eq!(found[0].token, "REVISAR");
        assert_eq!(found[0].priority, Priority::High);
        assert_eq!(validate_token("todo", &tokens), Err("Esse token já existe."));
        assert_eq!(validate_token("A B", &tokens), Err("Use só letras, números e _."));
        assert!(validate_token("FIXME", &tokens).is_ok());
    }

    #[test]
    fn files_on_disk_skip_binaries() {
        let dir = tempfile::tempdir().unwrap();
        let (code, binary) = (dir.path().join("a.cs"), dir.path().join("b.cs"));
        std::fs::write(&code, "// TODO: ler do disco").unwrap();
        std::fs::write(&binary, [0u8, 159, 146, 150, 0, 47, 47]).unwrap();
        assert_eq!(scan_file(&code, &default_tokens()).len(), 1);
        assert!(scan_file(&binary, &default_tokens()).is_empty());
    }

    #[test]
    fn an_unfinished_string_ends_at_the_line() {
        assert_eq!(
            tasks("a.js", "let a = \"aberta\n// TODO depois"),
            [task("TODO", 1, "TODO depois")]
        );
    }
}
