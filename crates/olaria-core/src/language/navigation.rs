//! Places in the code from the C# server's answers, and the member a member comes from
//! (OLARIA-042).

use std::{ops::Range, path::PathBuf};

use serde_json::Value;

use super::csharp::uri_to_path;
use crate::navigation::symbols::Symbol;

/// Where a definition or an implementation is. Positions start at 0, in UTF-16 units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    pub range: Range<(u32, u32)>,
}

/// Reads a `Location`, a `LocationLink` or an array of them. `null` is no place at all.
pub fn targets(answer: &Value) -> Vec<Target> {
    let mut found: Vec<Target> = Vec::new();
    let one = std::slice::from_ref(answer);
    for item in answer.as_array().map_or(one, Vec::as_slice) {
        let (uri, range) = match item.get("targetUri") {
            Some(uri) => (uri, &item["targetSelectionRange"]),
            None => (&item["uri"], &item["range"]),
        };
        let Some(path) = uri.as_str().and_then(uri_to_path) else { continue };
        let target = Target { path, range: range_of(range) };
        if !found.contains(&target) {
            found.push(target);
        }
    }
    found
}

pub(super) fn range_of(range: &Value) -> Range<(u32, u32)> {
    let position = |position: &Value| {
        let number = |key: &str| position[key].as_u64().unwrap_or(0) as u32;
        (number("line"), number("character"))
    };
    position(&range["start"])..position(&range["end"])
}

/// The member of a base type that `member` overrides or implements: the same name and the same
/// parameter types. Their names may differ.
pub fn base_member<'a>(
    member: &Symbol,
    base_type: &str,
    symbols: &'a [Symbol],
) -> Option<&'a Symbol> {
    let signature = signature(&member.name);
    symbols.iter().find(|symbol| {
        symbol.kind == member.kind
            && last_name(&symbol.container) == last_name(base_type)
            && self::signature(&symbol.name) == signature
    })
}

/// "Loja.Lista<T>" is "Lista".
fn last_name(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit('.').next().unwrap_or(name)
}

/// The name of a member and the types of its parameters: `Nome(int x, List<A, B> y)`.
fn signature(name: &str) -> (&str, Vec<&str>) {
    let Some((name, parameters)) = name.split_once('(') else { return (name, Vec::new()) };
    let parameters = parameters.trim_end_matches(')');
    let (mut types, mut depth, mut start) = (Vec::new(), 0, 0);
    for (at, c) in parameters.char_indices().chain([(parameters.len(), ',')]) {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                let parameter = parameters[start..at].trim();
                types.push(parameter.rsplit_once(' ').map_or(parameter, |(kind, _)| kind));
                start = at + 1;
            }
            _ => {}
        }
    }
    (name, types)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::navigation::symbols::SymbolKind;

    fn range(line: u32) -> Value {
        json!({"start": {"line": line, "character": 4}, "end": {"line": line, "character": 9}})
    }

    #[test]
    fn reads_every_shape_of_answer() {
        let location = json!({"uri": "file:///loja/Pedido.cs", "range": range(3)});
        let link = json!({
            "targetUri": "file:///loja/Pedido.cs",
            "targetRange": range(1),
            "targetSelectionRange": range(3),
        });
        let expected = Target { path: "/loja/Pedido.cs".into(), range: (3, 4)..(3, 9) };
        assert_eq!(targets(&location), std::slice::from_ref(&expected));
        assert_eq!(targets(&json!([link, location])), [expected]);
        assert!(targets(&Value::Null).is_empty());
    }

    fn member(name: &str, container: &str) -> Symbol {
        Symbol {
            name: name.into(),
            kind: SymbolKind::Method,
            container: container.into(),
            path: "/loja/Formas.cs".into(),
            line: 0,
            column: 0,
        }
    }

    #[test]
    fn the_base_member_has_the_same_parameter_types() {
        let symbols = [
            member("Nome(string x)", "Loja.Forma"),
            member("Nome(int x)", "Loja.Outra"),
            member("Nome(int outro)", "Loja.Forma"),
            member("Mapa(Dictionary<int, string> a, int b)", "Loja.Forma"),
        ];
        let base = |name: &str| base_member(&member(name, "Loja.Quadrado"), "Forma", &symbols);
        assert_eq!(base("Nome(int x)"), Some(&symbols[2]));
        assert_eq!(base("Mapa(Dictionary<int, string> x, int y)"), Some(&symbols[3]));
        assert_eq!(base("Nome()"), None);
    }
}
