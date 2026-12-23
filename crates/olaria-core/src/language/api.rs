//! Types and members as Class View and the Object Browser show them (OLARIA-048), whether they
//! come from source code (`class_view`) or from a compiled library (`dotnet::metadata`).

use std::path::PathBuf;

use roxmltree::{Document, Node};

pub use crate::navigation::symbols::SymbolKind;

/// Where a declaration is: line and column in UTF-16 units, both from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub path: PathBuf,
    pub position: (u32, u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiMember {
    /// Only the name, as code uses it.
    pub name: String,
    /// The name with the parameter types, or with the type after it.
    pub label: String,
    pub kind: SymbolKind,
    pub signature: String,
    pub summary: String,
    pub place: Option<Place>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiType {
    pub namespace: String,
    /// With the type parameters, and the outer type before a nested one: `Pedido<T>.Item`.
    pub name: String,
    pub kind: SymbolKind,
    /// As declared: `Documento`, `IEnumerable<T>`.
    pub bases: Vec<String>,
    pub signature: String,
    pub summary: String,
    pub members: Vec<ApiMember>,
    /// More than one when it is partial. None when it comes from a library.
    pub places: Vec<Place>,
}

impl ApiType {
    pub fn full_name(&self) -> String {
        match self.namespace.as_str() {
            "" => self.name.clone(),
            namespace => format!("{namespace}.{}", self.name),
        }
    }
}

/// The type a base refers to, without knowing the `using`s: the first with its name and number of
/// type parameters.
pub fn base_type<'a>(types: &'a [ApiType], base: &str) -> Option<&'a ApiType> {
    let wanted = simple_name(base);
    types.iter().find(|it| simple_name(&it.name) == wanted)
}

/// The types that have `base` among their bases.
pub fn derived_types<'a>(types: &'a [ApiType], base: &ApiType) -> Vec<&'a ApiType> {
    let wanted = simple_name(&base.name);
    let derives = |it: &&ApiType| it.bases.iter().any(|base| simple_name(base) == wanted);
    types.iter().filter(derives).collect()
}

/// `Loja.Repositorio<int, string>` as (`Repositorio`, 2).
fn simple_name(name: &str) -> (&str, usize) {
    let (mut depth, mut start, mut parameters) = (0, 0, 0);
    let mut end = name.len();
    for (at, letter) in name.char_indices() {
        match letter {
            '<' => {
                if depth == 0 {
                    end = at;
                    parameters = 1;
                }
                depth += 1;
            }
            '>' => depth -= 1,
            ',' if depth == 1 => parameters += 1,
            '.' if depth == 0 => {
                start = at + 1;
                end = name.len();
                parameters = 0;
            }
            _ => {}
        }
    }
    (name[start..end].trim(), parameters)
}

/// The types and members whose name has `query`, without looking at the case.
pub fn matches(name: &str, query: &str) -> bool {
    name.to_lowercase().contains(&query.trim().to_lowercase())
}

/// The `<summary>` of a documentation comment, as running text.
pub(crate) fn summary_of_comment(xml: &str) -> String {
    let xml = format!("<doc>{xml}</doc>");
    Document::parse(&xml).map(|document| summary(document.root_element())).unwrap_or_default()
}

/// The text of the `<summary>` right inside `node`.
pub(crate) fn summary(node: Node) -> String {
    let mut text = String::new();
    if let Some(summary) = node.children().find(|it| it.has_tag_name("summary")) {
        push_text(summary, &mut text);
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn push_text(node: Node, text: &mut String) {
    for child in node.children() {
        if let Some(words) = child.text().filter(|_| child.is_text()) {
            text.push_str(words);
        } else if child.has_children() {
            push_text(child, text);
            if child.has_tag_name("para") {
                text.push(' ');
            }
        } else if let Some(name) = ["cref", "langword", "name", "href"]
            .into_iter()
            .find_map(|attribute| child.attribute(attribute))
        {
            text.push_str(&reference(name));
        }
    }
}

/// `M:Loja.Pedido.Somar(System.Decimal)` as `Pedido.Somar`, and `T:Loja.Pedido` as `Pedido`.
fn reference(name: &str) -> String {
    let Some((kind, name)) = name.split_once(':').filter(|(kind, _)| kind.len() == 1) else {
        return name.to_owned();
    };
    let name = name.split('(').next().unwrap_or(name);
    let keep = if matches!(kind, "T" | "N" | "!") { 1 } else { 2 };
    let parts: Vec<&str> = name.split('.').collect();
    let parts = parts[parts.len().saturating_sub(keep)..].iter();
    parts.map(|part| part.split('`').next().unwrap_or(part)).collect::<Vec<_>>().join(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declared(name: &str, bases: &[&str]) -> ApiType {
        ApiType {
            namespace: "Loja".into(),
            name: name.into(),
            kind: SymbolKind::Class,
            bases: bases.iter().map(ToString::to_string).collect(),
            signature: String::new(),
            summary: String::new(),
            members: Vec::new(),
            places: Vec::new(),
        }
    }

    #[test]
    fn bases_are_found_by_name_and_number_of_type_parameters() {
        let types = [
            declared("Repositorio", &[]),
            declared("Repositorio<T>", &[]),
            declared("Pedidos", &["Loja.Repositorio<Lista<int, int>>"]),
        ];
        assert_eq!(base_type(&types, &types[2].bases[0]), Some(&types[1]));
        assert_eq!(derived_types(&types, &types[1]), [&types[2]]);
        assert!(derived_types(&types, &types[0]).is_empty());
    }

    #[test]
    fn the_summary_becomes_running_text() {
        let comment = "<summary>\n  Soma <paramref name=\"valor\"/> ao <see cref=\"T:Loja.Lista`1\"/>,\n  \
                       como <c>Adicionar</c> e <see cref=\"M:Loja.Caixa.Abrir(System.Int32)\"/>.\n</summary>\
                       <returns>Nada</returns>";
        assert_eq!(
            summary_of_comment(comment),
            "Soma valor ao Lista, como Adicionar e Caixa.Abrir."
        );
        assert_eq!(summary_of_comment("<summary>aberto"), "");
    }
}
