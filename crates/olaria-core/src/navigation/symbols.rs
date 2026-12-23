//! Symbols of the code (types and members) from the C# server's answers.

use std::path::PathBuf;

use serde_json::Value;

use super::Filter;
use crate::language::csharp::uri_to_path;

/// The kinds of symbol "Ir para Tudo" tells apart, with their icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymbolKind {
    Namespace,
    Class,
    Interface,
    Struct,
    Enum,
    Delegate,
    Method,
    Constructor,
    Property,
    Field,
    Event,
    EnumMember,
    Constant,
    Other,
}

impl SymbolKind {
    /// From the LSP's `SymbolKind` number.
    pub fn from_lsp(kind: u64) -> Self {
        match kind {
            3 | 4 => Self::Namespace,
            5 => Self::Class,
            6 => Self::Method,
            7 => Self::Property,
            8 => Self::Field,
            9 => Self::Constructor,
            10 => Self::Enum,
            11 => Self::Interface,
            12 => Self::Method,
            14 => Self::Constant,
            22 => Self::EnumMember,
            23 => Self::Struct,
            24 => Self::Event,
            _ => Self::Other,
        }
    }

    pub fn is_type(self) -> bool {
        matches!(self, Self::Class | Self::Interface | Self::Struct | Self::Enum | Self::Delegate)
    }

    pub fn is_member(self) -> bool {
        matches!(
            self,
            Self::Method
                | Self::Constructor
                | Self::Property
                | Self::Field
                | Self::Event
                | Self::EnumMember
                | Self::Constant
        )
    }

    /// Whether a symbol of this kind shows under the filter (`None` = "Tudo").
    pub fn fits(self, filter: Option<Filter>) -> bool {
        match filter {
            Some(Filter::Types) => self.is_type(),
            Some(Filter::Members) => self.is_member(),
            None | Some(Filter::Symbols) => self.is_type() || self.is_member(),
            Some(_) => false,
        }
    }

    /// The C# word, as Visual Studio shows on the right of a result.
    pub fn label(self) -> &'static str {
        match self {
            Self::Namespace => "namespace",
            Self::Class => "class",
            Self::Interface => "interface",
            Self::Struct => "struct",
            Self::Enum => "enum",
            Self::Delegate => "delegate",
            Self::Method => "método",
            Self::Constructor => "construtor",
            Self::Property => "propriedade",
            Self::Field => "campo",
            Self::Event => "evento",
            Self::EnumMember => "membro de enum",
            Self::Constant => "constante",
            Self::Other => "símbolo",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    /// The type or namespace it is in, like "Loja.Servicos".
    pub container: String,
    pub path: PathBuf,
    /// Position of the name, starting at 0.
    pub line: u32,
    pub column: u32,
}

/// Reads the answer of `workspace/symbol`: `SymbolInformation[]` or `WorkspaceSymbol[]`.
pub fn from_workspace_symbols(answer: &Value) -> Vec<Symbol> {
    let items = answer.as_array().into_iter().flatten();
    items
        .filter_map(|item| {
            let location = &item["location"];
            let path = uri_to_path(location["uri"].as_str()?)?;
            let start = &location["range"]["start"];
            Some(Symbol {
                name: clean_name(item["name"].as_str()?),
                kind: SymbolKind::from_lsp(item["kind"].as_u64()?),
                container: clean_container(item["containerName"].as_str().unwrap_or_default()),
                path,
                line: start["line"].as_u64().unwrap_or(0) as u32,
                column: start["character"].as_u64().unwrap_or(0) as u32,
            })
        })
        .collect()
}

/// Reads the answer of `textDocument/documentSymbol`, flat or as a tree, for one file.
pub fn from_document_symbols(answer: &Value, path: &std::path::Path) -> Vec<Symbol> {
    let mut symbols = Vec::new();
    for item in answer.as_array().into_iter().flatten() {
        if item.get("location").is_some() {
            let mut found = from_workspace_symbols(&Value::Array(vec![item.clone()]));
            found.iter_mut().for_each(|symbol| symbol.path = path.to_path_buf());
            symbols.extend(found);
        } else {
            nested(item, "", path, &mut symbols);
        }
    }
    symbols
}

fn nested(item: &Value, container: &str, path: &std::path::Path, symbols: &mut Vec<Symbol>) {
    let (Some(name), Some(kind)) = (item["name"].as_str(), item["kind"].as_u64()) else { return };
    let start = &item["selectionRange"]["start"];
    let name = clean_name(name);
    symbols.push(Symbol {
        name: name.clone(),
        kind: SymbolKind::from_lsp(kind),
        container: container.to_owned(),
        path: path.to_path_buf(),
        line: start["line"].as_u64().unwrap_or(0) as u32,
        column: start["character"].as_u64().unwrap_or(0) as u32,
    });
    let inner = match container {
        "" => name,
        container => format!("{container}.{name}"),
    };
    for child in item["children"].as_array().into_iter().flatten() {
        nested(child, &inner, path, symbols);
    }
}

fn clean_name(name: &str) -> String {
    name.trim().to_owned()
}

/// Roslyn says `in PedidoServico (project Loja (net10.0))` or `project Loja (net10.0)`; the list
/// shows `PedidoServico · Loja` and `Loja`.
fn clean_container(container: &str) -> String {
    let container = container.trim();
    let container = container.strip_prefix("in ").unwrap_or(container);
    let project = |text: &str| {
        let name = text.strip_prefix("project ").unwrap_or(text);
        name.split_once(" (").map_or(name, |(name, _)| name).to_owned()
    };
    match container.split_once(" (project ") {
        Some((inner, rest)) => format!("{inner} · {}", project(rest)),
        None => project(container),
    }
}

/// The part of the name that the search compares: without parameters.
pub fn search_name(name: &str) -> &str {
    name.split_once('(').map_or(name, |(bare, _)| bare)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn workspace_symbols_are_read() {
        let answer = json!([
            {"name": "PedidoServico", "kind": 5, "containerName": "Loja.Servicos",
             "location": {"uri": "file:///src/PedidoServico.cs",
                          "range": {"start": {"line": 13, "character": 13}, "end": {"line": 13, "character": 26}}}},
            {"name": "Salvar(Pedido)", "kind": 6,
             "location": {"uri": "file:///src/PedidoServico.cs",
                          "range": {"start": {"line": 21, "character": 4}, "end": {"line": 21, "character": 10}}}},
            {"name": "sem local", "kind": 5},
        ]);
        let symbols = from_workspace_symbols(&answer);
        assert_eq!(symbols.len(), 2);
        assert_eq!(symbols[0].kind, SymbolKind::Class);
        assert_eq!(symbols[0].container, "Loja.Servicos");
        assert_eq!((symbols[1].line, symbols[1].column), (21, 4));
        assert_eq!(search_name(&symbols[1].name), "Salvar");
    }

    #[test]
    fn roslyn_containers_are_shortened() {
        assert_eq!(clean_container("project Loja (net10.0)"), "Loja");
        assert_eq!(
            clean_container("in PedidoServico (project Loja (net10.0))"),
            "PedidoServico · Loja"
        );
        assert_eq!(clean_container("Loja.Servicos"), "Loja.Servicos");
        assert_eq!(clean_container(""), "");
    }

    #[test]
    fn document_symbols_as_a_tree() {
        let answer = json!([{
            "name": "PedidoServico", "kind": 5,
            "range": {"start": {"line": 2, "character": 0}, "end": {"line": 9, "character": 1}},
            "selectionRange": {"start": {"line": 2, "character": 13}, "end": {"line": 2, "character": 26}},
            "children": [{
                "name": "Total", "kind": 7,
                "range": {"start": {"line": 4, "character": 4}, "end": {"line": 4, "character": 30}},
                "selectionRange": {"start": {"line": 4, "character": 15}, "end": {"line": 4, "character": 20}},
            }],
        }]);
        let symbols = from_document_symbols(&answer, std::path::Path::new("/a.cs"));
        assert_eq!(symbols.len(), 2);
        assert_eq!(symbols[1].container, "PedidoServico");
        assert_eq!(symbols[1].kind, SymbolKind::Property);
        assert_eq!(symbols[1].path, std::path::Path::new("/a.cs"));
    }

    #[test]
    fn filters_choose_kinds() {
        assert!(SymbolKind::Class.fits(Some(Filter::Types)));
        assert!(!SymbolKind::Class.fits(Some(Filter::Members)));
        assert!(SymbolKind::Property.fits(None));
        assert!(!SymbolKind::Namespace.fits(None));
        assert!(!SymbolKind::Method.fits(Some(Filter::Files)));
    }
}
