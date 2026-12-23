//! Code snippets in Visual Studio's `.snippet` format (OLARIA-036): the built-in C# ones and the
//! ones the user imports, expanded with fields that move with `Tab`.

mod builtin;
mod catalog;
mod expand;
mod functions;
mod parse;
mod session;

use std::path::PathBuf;

pub use catalog::{Catalog, ImportError, builtin, import};
pub use expand::{Context, ExpandedField, Expansion, expand};
pub use functions::{class_name, missing_usings};
pub use parse::{ParseError, parse};
pub use session::Session;

/// What a snippet can do: be typed by its shortcut, surround a selection or both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SnippetKinds {
    pub expansion: bool,
    pub surrounds_with: bool,
}

/// A function that fills a field when the snippet is inserted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnippetFn {
    /// The name of the class around the cursor.
    ClassName,
    /// The type name, without `global::` and the namespace.
    SimpleTypeName(String),
    /// Left as the default; Roslyn fills the cases later, if it can.
    GenerateSwitchCases(String),
}

/// A placeholder of the snippet: `Literal` or `Object` in the `.snippet` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub id: String,
    pub default: String,
    pub tooltip: String,
    pub function: Option<SnippetFn>,
    pub editable: bool,
}

/// A piece of the code of the snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Field(String),
    End,
    Selected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnippetSource {
    Builtin,
    User(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub title: String,
    pub shortcut: Option<String>,
    pub description: String,
    pub author: String,
    /// As in the file: `CSharp`, `XML`, `Razor`.
    pub language: String,
    pub kinds: SnippetKinds,
    pub fields: Vec<Field>,
    pub body: Vec<Piece>,
    /// Namespaces the code needs; a missing `using` is added with it.
    pub imports: Vec<String>,
    pub source: SnippetSource,
}

impl Snippet {
    /// The name shown in lists: the shortcut, or the title when there is none.
    pub fn name(&self) -> &str {
        self.shortcut.as_deref().unwrap_or(&self.title)
    }

    pub fn is_csharp(&self) -> bool {
        self.language.eq_ignore_ascii_case("csharp")
    }
}
