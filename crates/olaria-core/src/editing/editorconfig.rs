//! `.editorconfig` rules that Olaria applies.

use std::path::Path;

use ec4rs::property::{
    EndOfLine, FinalNewline, IndentSize, IndentStyle, MaxLineLen, TabWidth, TrimTrailingWs,
};

use crate::editing::document::LineEnding;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorStyle {
    pub use_tabs: bool,
    pub indent: usize,
    pub line_ending: Option<LineEnding>,
    pub trim_trailing_whitespace: bool,
    pub final_newline: Option<bool>,
    pub max_line_length: Option<usize>,
    /// Columns of the `guidelines` key, the same one Visual Studio's extension reads.
    pub guidelines: Vec<usize>,
}

impl Default for EditorStyle {
    fn default() -> Self {
        Self {
            use_tabs: false,
            indent: 4,
            line_ending: None,
            trim_trailing_whitespace: false,
            final_newline: None,
            max_line_length: None,
            guidelines: Vec::new(),
        }
    }
}

impl EditorStyle {
    /// Rules for a file. Without `.editorconfig`, or with an invalid one, the defaults apply.
    pub fn for_file(path: &Path) -> Self {
        let Ok(mut properties) = ec4rs::properties_of(path) else { return Self::default() };
        properties.use_fallbacks();
        let default = Self::default();
        let width = match properties.get::<IndentSize>() {
            Ok(IndentSize::Value(size)) => Some(size),
            _ => properties.get::<TabWidth>().ok().map(|TabWidth::Value(width)| width),
        };
        Self {
            use_tabs: matches!(properties.get::<IndentStyle>(), Ok(IndentStyle::Tabs)),
            indent: width.filter(|width| (1..=16).contains(width)).unwrap_or(default.indent),
            line_ending: match properties.get::<EndOfLine>() {
                Ok(EndOfLine::Lf) => Some(LineEnding::Lf),
                Ok(EndOfLine::CrLf) => Some(LineEnding::CrLf),
                _ => None,
            },
            trim_trailing_whitespace: matches!(
                properties.get::<TrimTrailingWs>(),
                Ok(TrimTrailingWs::Value(true))
            ),
            final_newline: match properties.get::<FinalNewline>() {
                Ok(FinalNewline::Value(value)) => Some(value),
                _ => None,
            },
            max_line_length: match properties.get::<MaxLineLen>() {
                Ok(MaxLineLen::Value(length)) => Some(length),
                _ => None,
            },
            guidelines: parse_guidelines(properties.get_raw_for_key("guidelines").into_str()),
        }
    }

    /// Where to draw column guides for this file: `guidelines`, else `max_line_length`. Empty
    /// when the `.editorconfig` says nothing, so the user's option applies.
    pub fn column_guides(&self) -> Vec<usize> {
        match (&self.guidelines[..], self.max_line_length) {
            ([], Some(length)) => vec![length],
            (columns, _) => columns.to_vec(),
        }
    }

    /// Ranges to replace before saving, in bytes, from start to end and without overlap.
    ///
    /// Only the differences: replacing the whole text would lose the cursor and the history.
    pub fn fixes(&self, text: &str) -> Vec<(std::ops::Range<usize>, &'static str)> {
        let mut fixes = Vec::new();
        let content_end = match self.final_newline {
            Some(_) => text.trim_end_matches('\n').len(),
            None => text.len(),
        };
        if self.trim_trailing_whitespace {
            let mut start = 0;
            for line in text[..content_end].split_inclusive('\n') {
                let body = line.strip_suffix('\n').unwrap_or(line);
                let kept = body.trim_end_matches([' ', '\t']).len();
                if kept < body.len() {
                    fixes.push((start + kept..start + body.len(), ""));
                }
                start += line.len();
            }
        }
        match self.final_newline {
            Some(true) if content_end > 0 && text.len() == content_end => {
                fixes.push((content_end..content_end, "\n"));
            }
            Some(false) if text.len() > content_end => fixes.push((content_end..text.len(), "")),
            _ => {}
        }
        fixes
    }
}

/// `guidelines = 80, 120` or, like the extension, `80 1px dotted, 120 2px solid red`: the colors
/// and styles are ignored, the theme decides them.
fn parse_guidelines(value: &str) -> Vec<usize> {
    let mut columns: Vec<usize> = value
        .split(',')
        .filter_map(|item| item.split_whitespace().next()?.parse().ok())
        .filter(|column| (1..=1000).contains(column))
        .collect();
    columns.sort_unstable();
    columns.dedup();
    columns
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn apply(style: &EditorStyle, text: &str) -> String {
        let mut result = text.to_owned();
        for (range, replacement) in style.fixes(text).into_iter().rev() {
            result.replace_range(range, replacement);
        }
        result
    }

    #[test]
    fn rules_follow_the_file_pattern() {
        let dir = tempfile::tempdir().unwrap();
        let rules = "root = true\n[*]\nindent_style = space\nindent_size = 2\nend_of_line = crlf\n\
                     [*.cs]\nindent_size = 4\ntrim_trailing_whitespace = true\n\
                     insert_final_newline = true\nmax_line_length = 120\n[Makefile]\nindent_style = tab\n";
        fs::write(dir.path().join(".editorconfig"), rules).unwrap();
        let style = |name: &str| EditorStyle::for_file(&dir.path().join(name));

        assert_eq!(style("a.json").indent, 2);
        assert!(style("Makefile").use_tabs);
        let cs = style("a.cs");
        assert_eq!((cs.indent, cs.max_line_length), (4, Some(120)));
        assert_eq!(cs.line_ending, Some(LineEnding::CrLf));
        assert_eq!((cs.trim_trailing_whitespace, cs.final_newline), (true, Some(true)));
        assert_eq!(cs.column_guides(), [120]);
        assert!(style("a.json").column_guides().is_empty());
    }

    #[test]
    fn guidelines_come_before_max_line_length() {
        let dir = tempfile::tempdir().unwrap();
        let rules = "root = true\n[*]\nmax_line_length = 100\nguidelines = 120 1px dotted, 80, x, 0\n\
                     [*.md]\nguidelines = unset\n";
        fs::write(dir.path().join(".editorconfig"), rules).unwrap();
        let cs = EditorStyle::for_file(&dir.path().join("a.cs"));
        assert_eq!(cs.guidelines, [80, 120]);
        assert_eq!(cs.column_guides(), [80, 120]);
        assert_eq!(EditorStyle::for_file(&dir.path().join("a.md")).column_guides(), [100]);
    }

    #[test]
    fn fixes_trim_and_end_with_one_newline() {
        let style = EditorStyle {
            trim_trailing_whitespace: true,
            final_newline: Some(true),
            ..Default::default()
        };
        assert_eq!(apply(&style, "a  \n\tb\t\n  \nc "), "a\n\tb\n\nc\n");
        assert_eq!(apply(&style, "a\n"), "a\n");
        assert_eq!(apply(&style, ""), "");
        let without = EditorStyle { final_newline: Some(false), ..Default::default() };
        assert_eq!(apply(&without, "a  \n\n"), "a  ");
        assert!(EditorStyle::default().fixes("a  \n\n").is_empty());
    }
}
