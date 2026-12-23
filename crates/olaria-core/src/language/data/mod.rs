//! Editors of data files (OLARIA-039): JSON, YAML, XML and Markdown, all inside the Olaria,
//! without language servers to install.

pub mod json;
pub mod markdown;
pub mod msbuild;
pub mod schema;
pub mod schemas;
pub mod xml;
pub mod yaml;

use std::{ffi::OsStr, ops::Range, path::Path};

pub use super::problem::Severity;

/// Which data editor a file gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataKind {
    /// `comments`: the file accepts comments and a final comma (JSON with comments), as
    /// `tsconfig.json` and the .NET settings files.
    Json {
        comments: bool,
    },
    Yaml,
    /// `msbuild`: a project file, which completes MSBuild elements and properties.
    Xml {
        msbuild: bool,
    },
    Markdown,
}

impl DataKind {
    pub fn of(path: &Path) -> Option<Self> {
        let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default().to_lowercase();
        let extension = path.extension().and_then(OsStr::to_str).unwrap_or_default();
        Some(match extension.to_lowercase().as_str() {
            "json" => Self::Json { comments: accepts_comments(&name) },
            "jsonc" => Self::Json { comments: true },
            "yml" | "yaml" => Self::Yaml,
            "csproj" | "fsproj" | "vbproj" | "props" | "targets" => Self::Xml { msbuild: true },
            "xml" | "nuspec" | "resx" | "xaml" | "config" | "slnx" => Self::Xml { msbuild: false },
            "md" | "markdown" => Self::Markdown,
            _ => return None,
        })
    }
}

/// The .NET and TypeScript configuration files accept comments.
fn accepts_comments(name: &str) -> bool {
    name.starts_with("appsettings")
        || name.starts_with("tsconfig")
        || name.starts_with("jsconfig")
        || name == "launchsettings.json"
        || name.ends_with(".jsonc")
}

/// An error or warning of a data file, as a byte range of its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataProblem {
    pub range: Range<usize>,
    pub severity: Severity,
    pub message: String,
}

impl DataProblem {
    pub fn error(range: Range<usize>, message: impl Into<String>) -> Self {
        Self { range, severity: Severity::Error, message: message.into() }
    }

    pub fn warning(range: Range<usize>, message: impl Into<String>) -> Self {
        Self { range, severity: Severity::Warning, message: message.into() }
    }
}

/// A value read from JSON or YAML, with where it is in the text.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub span: Range<usize>,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Node>),
    Object(Vec<Member>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub key: String,
    pub key_span: Range<usize>,
    pub value: Node,
}

impl Value {
    /// The JSON Schema type names this value has.
    pub fn is_type(&self, name: &str) -> bool {
        match (self, name) {
            (Self::Null, "null") | (Self::Bool(_), "boolean") | (Self::String(_), "string") => true,
            (Self::Number(_), "number") => true,
            (Self::Number(number), "integer") => number.fract() == 0.0,
            (Self::Array(_), "array") | (Self::Object(_), "object") => true,
            _ => false,
        }
    }

    /// The value as `serde_json`, to compare with `enum` and `const`.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Null => serde_json::Value::Null,
            Self::Bool(value) => (*value).into(),
            Self::Number(number) if number.fract() == 0.0 && number.abs() < 9e15 => {
                (*number as i64).into()
            }
            Self::Number(number) => (*number).into(),
            Self::String(text) => text.clone().into(),
            Self::Array(items) => items.iter().map(|item| item.value.to_json()).collect(),
            Self::Object(members) => serde_json::Value::Object(
                members
                    .iter()
                    .map(|member| (member.key.clone(), member.value.value.to_json()))
                    .collect(),
            ),
        }
    }
}

/// One step of the way from the root to a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Key(String),
    Index(usize),
}

/// Where the cursor is, for completions and hints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The object or array the cursor is in, from the root; with `Slot::Value`, also the key.
    pub path: Vec<Segment>,
    pub slot: Slot,
    /// Keys the object already has, which are not offered again.
    pub existing: Vec<String>,
    /// What a chosen item replaces: the word or the string being typed.
    pub replace: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Key,
    Value,
}

/// An item of the completion list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub label: String,
    pub insert: String,
    pub kind: SuggestionKind,
    pub detail: Option<String>,
    pub documentation: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionKind {
    Property,
    Value,
    Element,
    Attribute,
}

/// The byte offset of a line and column (both from 0, the column in characters).
pub fn offset_of(text: &str, line: usize, column: usize) -> usize {
    let start = text.split_inclusive('\n').take(line).map(str::len).sum::<usize>();
    let rest = &text[start.min(text.len())..];
    let line_text = rest.split('\n').next().unwrap_or_default();
    start + line_text.char_indices().nth(column).map_or(line_text.len(), |(at, _)| at)
}

/// The word around `offset` that a completion replaces: letters, digits, `_`, `-`, `.` and `$`.
pub fn word_at(text: &str, offset: usize) -> Range<usize> {
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '$');
    let start = text[..offset].char_indices().rev().take_while(|(_, c)| is_word(*c)).last();
    let end = text[offset..].char_indices().find(|(_, c)| !is_word(*c));
    start.map_or(offset, |(at, _)| at)..end.map_or(text.len(), |(at, _)| offset + at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_name() {
        assert_eq!(
            DataKind::of(Path::new("appsettings.Development.json")),
            Some(DataKind::Json { comments: true })
        );
        assert_eq!(
            DataKind::of(Path::new("package.json")),
            Some(DataKind::Json { comments: false })
        );
        assert_eq!(DataKind::of(Path::new("Loja.csproj")), Some(DataKind::Xml { msbuild: true }));
        assert_eq!(DataKind::of(Path::new("ci.yml")), Some(DataKind::Yaml));
        assert_eq!(DataKind::of(Path::new("Pedido.cs")), None);
    }

    #[test]
    fn offsets_and_words() {
        let text = "ab\nção: x\n";
        assert_eq!(offset_of(text, 1, 3), 8);
        assert_eq!(&text[word_at(text, 5)], "ção");
        assert_eq!(word_at("a: ", 3), 3..3);
    }
}
