//! Comment and uncomment code, with the markers of each language (`Ctrl+K, Ctrl+C` and friends).

use std::{ops::Range, path::Path};

use crate::editing::line_ops::{EditPlan, Lines, Sel, plan_with_mapped};

/// The comment markers of a language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommentStyle {
    pub line: Option<&'static str>,
    pub block: Option<(&'static str, &'static str)>,
}

const C_LIKE: CommentStyle = CommentStyle { line: Some("//"), block: Some(("/*", "*/")) };
const MARKUP: CommentStyle = CommentStyle { line: None, block: Some(("<!--", "-->")) };
const HASH: CommentStyle = CommentStyle { line: Some("#"), block: None };

impl CommentStyle {
    /// Markers for a file, by its extension or name. `None` for plain text.
    pub fn for_path(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        if matches!(name.as_str(), ".editorconfig" | ".gitignore" | ".gitattributes" | "dockerfile")
        {
            return Some(HASH);
        }
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "cs" | "csx" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "json" | "jsonc"
            | "razor" | "cshtml" | "scss" | "less" => C_LIKE,
            "css" => CommentStyle { line: None, block: Some(("/*", "*/")) },
            "xml" | "csproj" | "fsproj" | "vbproj" | "props" | "targets" | "slnx" | "config"
            | "html" | "htm" | "xaml" | "axaml" | "resx" | "md" | "nuspec" | "runsettings" => {
                MARKUP
            }
            "yml" | "yaml" | "sh" | "bash" | "ps1" | "http" | "rest" | "toml" | "py" => HASH,
            "sql" => CommentStyle { line: Some("--"), block: Some(("/*", "*/")) },
            _ => return None,
        })
    }
}

/// The lines that are not blank.
fn code_lines<'a>(lines: &'a Lines, block: Range<usize>) -> impl Iterator<Item = usize> + 'a {
    block.filter(|line| !lines.content(*line).trim().is_empty())
}

/// A selection inside one line, short of the whole line's code: commented with a block comment.
fn is_inline(lines: &Lines, sel: &Sel) -> bool {
    let line = lines.line_of(sel.start());
    if sel.is_empty() || lines.line_of(sel.end()) != line {
        return false;
    }
    let content = lines.content(line);
    let code =
        lines.start(line) + lines.indent(line).len()..lines.start(line) + content.trim_end().len();
    sel.start() > code.start || sel.end() < code.end
}

/// Whether a line starts with the line marker, or is wrapped in the block one.
fn is_commented(content: &str, style: &CommentStyle) -> bool {
    let code = content.trim();
    match (style.line, style.block) {
        (Some(marker), _) => code.starts_with(marker),
        (None, Some((open, close))) => code.starts_with(open) && code.ends_with(close),
        (None, None) => false,
    }
}

/// `Ctrl+K, Ctrl+C` (`on`) and `Ctrl+K, Ctrl+U`.
pub fn comment(text: &str, sels: &[Sel], style: &CommentStyle, on: bool) -> EditPlan {
    let lines = Lines::new(text);
    let mut edits = Vec::new();
    for (block, members) in lines.blocks(sels) {
        if let ([sel], Some((open, close))) = (members.as_slice(), style.block)
            && is_inline(&lines, sel)
        {
            edits.extend(match on {
                true => wrap(sel.range(), open, close),
                false => unwrap(text, sel.range(), open, close),
            });
            continue;
        }
        edits.extend(match on {
            true => comment_lines(&lines, block, style),
            false => uncomment_lines(&lines, block, style),
        });
    }
    plan_with_mapped(sels, edits)
}

/// `Ctrl+K, Ctrl+/`: uncomments when every non-blank line is commented, comments otherwise.
pub fn toggle_line_comment(text: &str, sels: &[Sel], style: &CommentStyle) -> EditPlan {
    let lines = Lines::new(text);
    let mut edits = Vec::new();
    for (block, _) in lines.blocks(sels) {
        let all =
            code_lines(&lines, block.clone()).all(|line| is_commented(lines.content(line), style));
        edits.extend(match all {
            true => uncomment_lines(&lines, block, style),
            false => comment_lines(&lines, block, style),
        });
    }
    plan_with_mapped(sels, edits)
}

/// `Ctrl+Shift+/`: wraps the selection (or the cursor's line) in a block comment, or removes the
/// one around it. Languages without block comments use line comments.
pub fn toggle_block_comment(text: &str, sels: &[Sel], style: &CommentStyle) -> EditPlan {
    let Some((open, close)) = style.block else {
        return toggle_line_comment(text, sels, style);
    };
    let lines = Lines::new(text);
    let mut sorted = sels.to_vec();
    sorted.sort_by_key(Sel::start);
    let mut edits = Vec::new();
    for sel in &sorted {
        let range = match sel.is_empty() {
            true => {
                let line = lines.line_of(sel.head);
                let start = lines.start(line) + lines.indent(line).len();
                start..lines.start(line) + lines.content(line).trim_end().len()
            }
            false => sel.range(),
        };
        let inner = text[range.clone()].trim();
        edits.extend(match inner.starts_with(open) && inner.ends_with(close) {
            true => unwrap(text, range, open, close),
            false => wrap(range, open, close),
        });
    }
    plan_with_mapped(sels, edits)
}

fn wrap(range: Range<usize>, open: &str, close: &str) -> Vec<(Range<usize>, String)> {
    vec![
        (range.start..range.start, format!("{open} ")),
        (range.end..range.end, format!(" {close}")),
    ]
}

/// Removes the block markers at the ends of `range` (spaces around them allowed), with one space
/// inside each.
fn unwrap(text: &str, range: Range<usize>, open: &str, close: &str) -> Vec<(Range<usize>, String)> {
    let part = &text[range.clone()];
    let lead = part.len() - part.trim_start().len();
    let trail = part.len() - part.trim_end().len();
    let code = range.start + lead..range.end - trail;
    let inner = &text[code.clone()];
    if !(inner.starts_with(open) && inner.ends_with(close))
        || inner.len() < open.len() + close.len()
    {
        return Vec::new();
    }
    let mut open_end = code.start + open.len();
    if text[open_end..].starts_with(' ') && open_end < code.end - close.len() {
        open_end += 1;
    }
    let mut close_start = code.end - close.len();
    if close_start > open_end && text[..close_start].ends_with(' ') {
        close_start -= 1;
    }
    vec![(code.start..open_end, String::new()), (close_start..code.end, String::new())]
}

fn comment_lines(
    lines: &Lines,
    block: Range<usize>,
    style: &CommentStyle,
) -> Vec<(Range<usize>, String)> {
    let code: Vec<usize> = code_lines(lines, block).collect();
    let column = code.iter().map(|line| lines.indent(*line).len()).min().unwrap_or(0);
    let mut edits = Vec::new();
    for line in code {
        let at = lines.start(line) + column;
        match (style.line, style.block) {
            (Some(marker), _) => edits.push((at..at, format!("{marker} "))),
            (None, Some((open, close))) => {
                let end = lines.start(line) + lines.content(line).trim_end().len();
                edits.extend(wrap(at..end, open, close));
            }
            (None, None) => {}
        }
    }
    edits
}

fn uncomment_lines(
    lines: &Lines,
    block: Range<usize>,
    style: &CommentStyle,
) -> Vec<(Range<usize>, String)> {
    let mut edits = Vec::new();
    for line in code_lines(lines, block) {
        let content = lines.content(line);
        let at = lines.start(line) + lines.indent(line).len();
        match (style.line, style.block) {
            (Some(marker), _) if content.trim_start().starts_with(marker) => {
                let mut end = at + marker.len();
                if content[end - lines.start(line)..].starts_with(' ') {
                    end += 1;
                }
                edits.push((at..end, String::new()));
            }
            (_, Some((open, close))) => {
                let end = lines.start(line) + content.trim_end().len();
                edits.extend(unwrap(lines.text(), at..end, open, close));
            }
            _ => {}
        }
    }
    edits
}

#[cfg(test)]
mod tests;
