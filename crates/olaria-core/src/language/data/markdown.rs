//! Markdown: the blocks of the text by line, so the preview follows the editor, and the
//! formatting buttons.

/// The line (from 0) where each block of the text starts: paragraphs, titles, lists, quotes,
/// tables and code blocks. The preview has the same blocks in the same order.
pub fn block_lines(text: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut in_block = false;
    let mut fence: Option<&str> = None;
    let mut in_list = false;
    for (line, content) in text.lines().enumerate() {
        let trimmed = content.trim_start();
        if let Some(marker) = fence {
            if trimmed.starts_with(marker) {
                fence = None;
            }
            continue;
        }
        if trimmed.is_empty() {
            in_block = false;
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = Some(&trimmed[..3]);
            starts.push(line);
            in_block = false;
            continue;
        }
        let is_title = trimmed.starts_with('#');
        let is_item = is_list_item(trimmed);
        // The items of one list make one block.
        if is_title || !in_block || (is_item && !in_list) {
            starts.push(line);
        }
        in_list = is_item || (in_list && in_block);
        in_block = !is_title;
    }
    starts
}

fn is_list_item(line: &str) -> bool {
    let line = line.trim_start();
    if line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ") {
        return true;
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && line[digits..].starts_with(". ")
}

/// Which block the editor's `line` is in.
pub fn block_at(blocks: &[usize], line: usize) -> usize {
    blocks.partition_point(|start| *start <= line).saturating_sub(1)
}

/// A formatting button of the Markdown editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Code,
    Link,
    BulletList,
    NumberedList,
}

/// The selected text after a formatting button: the markers around it, or removed if it
/// already had them; lists add the marker to each line. Returns the new text and where the
/// selection goes inside it.
pub fn apply(format: Format, selected: &str) -> (String, std::ops::Range<usize>) {
    let wrap = |marker: &str| {
        if let Some(inner) =
            selected.strip_prefix(marker).and_then(|rest| rest.strip_suffix(marker))
            && !inner.is_empty()
        {
            return (inner.to_owned(), 0..inner.len());
        }
        let text = format!("{marker}{selected}{marker}");
        (text, marker.len()..marker.len() + selected.len())
    };
    match format {
        Format::Bold => wrap("**"),
        Format::Italic => wrap("*"),
        Format::Code if selected.contains('\n') => {
            let text = format!("```\n{selected}\n```");
            (text, 4..4 + selected.len())
        }
        Format::Code => wrap("`"),
        Format::Link => {
            let label = if selected.is_empty() { "texto" } else { selected };
            let text = format!("[{label}](url)");
            let url = label.len() + 3;
            (text, url..url + 3)
        }
        Format::BulletList | Format::NumberedList => {
            let lines: Vec<String> = selected
                .split('\n')
                .enumerate()
                .map(|(ix, line)| match format {
                    Format::BulletList => format!("- {line}"),
                    _ => format!("{}. {line}", ix + 1),
                })
                .collect();
            let text = lines.join("\n");
            let len = text.len();
            (text, len..len)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_by_line() {
        let text = "# Olaria\n\nIDE nativa\npara C#.\n\n- um\n- dois\n\n```rust\nfn a() {}\n\n```\n## Fim\ntexto\n";
        assert_eq!(block_lines(text), [0, 2, 5, 8, 12, 13]);
        let blocks = block_lines(text);
        assert_eq!(block_at(&blocks, 3), 1);
        assert_eq!(block_at(&blocks, 10), 3);
        assert_eq!(block_at(&blocks, 0), 0);
    }

    #[test]
    fn formatting_buttons() {
        assert_eq!(apply(Format::Bold, "Olaria"), ("**Olaria**".into(), 2..8));
        assert_eq!(apply(Format::Bold, "**Olaria**"), ("Olaria".into(), 0..6));
        assert_eq!(apply(Format::Code, "x"), ("`x`".into(), 1..2));
        assert_eq!(apply(Format::Link, "site"), ("[site](url)".into(), 7..10));
        assert_eq!(apply(Format::NumberedList, "a\nb").0, "1. a\n2. b");
        assert_eq!(apply(Format::Italic, "").0, "**");
    }
}
