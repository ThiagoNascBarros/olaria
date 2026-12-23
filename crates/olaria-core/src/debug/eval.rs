//! Values of the debugged program: reading them from the adapter, comparing stops and explaining
//! what could not be evaluated.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A value as the debugger shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub kind: String,
    /// Nonzero when there are fields inside. Only valid until the program moves.
    pub reference: i64,
    /// Expression that gives this value, to change it or watch it.
    pub expression: Option<String>,
}

/// Name `netcoredbg` gives to the group of static fields.
const STATIC_MEMBERS: &str = "Static members";

impl Variable {
    /// One of the `variables` of a `variables` response.
    pub fn from_json(value: &Value) -> Self {
        let text = |field: &str| value[field].as_str().unwrap_or_default();
        let is_group = text("name") == STATIC_MEMBERS;
        Self {
            name: if is_group { "Membros estáticos" } else { text("name") }.to_owned(),
            value: text("value").to_owned(),
            kind: text("type").to_owned(),
            reference: value["variablesReference"].as_i64().unwrap_or_default(),
            expression: value["evaluateName"]
                .as_str()
                .filter(|name| !name.is_empty() && !is_group)
                .map(str::to_owned),
        }
    }

    /// The body of an `evaluate` response.
    pub fn from_evaluation(expression: &str, body: &Value) -> Self {
        let text = |field: &str| body[field].as_str().unwrap_or_default().to_owned();
        Self {
            name: expression.to_owned(),
            value: text("result"),
            kind: text("type"),
            reference: body["variablesReference"].as_i64().unwrap_or_default(),
            expression: Some(expression.to_owned()),
        }
    }

    /// What takes the place of a value that could not be evaluated.
    pub fn failed(expression: &str, message: &str) -> Self {
        Self { name: expression.to_owned(), value: explain(message), ..Self::default() }
    }

    pub fn is_error(&self) -> bool {
        self.expression.is_none()
            && self.kind.is_empty()
            && self.reference == 0
            && !self.value.is_empty()
    }

    pub fn is_string(&self) -> bool {
        self.kind == "string" && self.value.starts_with('"')
    }

    /// Whether it is an array or a collection whose items [`storage`] knows how to reach.
    pub fn is_collection(&self) -> bool {
        self.reference != 0 && (self.kind.ends_with(']') || storage(&self.kind).is_some())
    }

    /// The text of a `string`, without the quotes and escapes of the debugger.
    pub fn text(&self) -> Option<String> {
        self.is_string().then(|| unescape(&self.value))
    }
}

/// Where a collection of .NET keeps its items: the array and the field that says how many it uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Storage {
    pub items: &'static str,
    pub size: &'static str,
    /// The array holds entries, with the item in `value` (and, in a dictionary, `key`).
    pub entries: bool,
}

/// `None` for types whose fields say nothing about items.
pub fn storage(kind: &str) -> Option<Storage> {
    let name = kind.split('<').next()?.rsplit('.').next()?;
    let list = |items, size| Some(Storage { items, size, entries: false });
    match name {
        "List" | "Stack" => list("_items", "_size"),
        "Dictionary" | "HashSet" => {
            Some(Storage { items: "_entries", size: "_count", entries: true })
        }
        _ => None,
    }
}

fn unescape(literal: &str) -> String {
    let inner = literal.strip_prefix('"').unwrap_or(literal);
    let inner = inner.strip_suffix('"').unwrap_or(inner);
    let mut text = String::with_capacity(inner.len());
    let mut letters = inner.chars();
    while let Some(letter) = letters.next() {
        if letter != '\\' {
            text.push(letter);
            continue;
        }
        match letters.next() {
            Some('n') => text.push('\n'),
            Some('r') => text.push('\r'),
            Some('t') => text.push('\t'),
            Some('0') => text.push('\0'),
            Some(other @ ('\\' | '"' | '\'')) => text.push(other),
            Some(other) => text.extend(['\\', other]),
            None => text.push('\\'),
        }
    }
    text
}

/// Splits `total = 3` into what changes and its new value. `None` when nothing is assigned.
pub fn assignment(text: &str) -> Option<(&str, &str)> {
    let mut quote = None;
    let mut depth = 0_i32;
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        match (quote, byte) {
            (Some(_), b'\\') => index += 1,
            (Some(open), _) if open == byte => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b'(' | b'[' | b'{') => depth += 1,
            (None, b')' | b']' | b'}') => depth -= 1,
            (None, b'=') if depth == 0 => {
                let is_operator = matches!(bytes.get(index + 1), Some(b'=' | b'>'))
                    || (index > 0 && b"=!<>+-*/%&|^?".contains(&bytes[index - 1]));
                if is_operator {
                    return None;
                }
                let (target, value) = (text[..index].trim(), text[index + 1..].trim());
                return (!target.is_empty() && !value.is_empty()).then_some((target, value));
            }
            _ => {}
        }
        index += 1;
    }
    None
}

/// Says in Portuguese why the debugger could not evaluate or change something.
pub fn explain(message: &str) -> String {
    let message = message.trim();
    let quoted = || message.split('\'').nth(1).unwrap_or_default();
    if message.contains("does not exist in the current context") {
        format!("O nome '{}' não existe no contexto atual", quoted())
    } else if message.contains("cannot be assigned to") {
        format!("'{}' não pode ser alterado", quoted())
    } else if message.contains("SyntaxKindNotImplementedException") {
        "O depurador não avalia este tipo de expressão".to_owned()
    } else if message.contains("0x8") {
        "O depurador não conseguiu avaliar a expressão".to_owned()
    } else {
        message.strip_prefix("error: ").unwrap_or(message).to_owned()
    }
}

/// How the debugger wants a new value of this type written.
pub fn literal(kind: &str, value: &str) -> String {
    let value = value.trim();
    match kind {
        "decimal" if value.ends_with(|letter: char| letter.is_ascii_digit()) => format!("{value}m"),
        _ => value.to_owned(),
    }
}

/// A DataTip fixed in the code, which stays between sessions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedTip {
    pub path: PathBuf,
    /// 0-based.
    pub line: usize,
    pub expression: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_a_variable_and_renames_the_static_group() {
        let variable = Variable::from_json(&json!({
            "evaluateName": "pedido.Cliente", "name": "Cliente", "type": "string",
            "value": "\"Zé \\\"x\\\"\\n\"", "variablesReference": 0
        }));
        assert_eq!(variable.expression.as_deref(), Some("pedido.Cliente"));
        assert_eq!(variable.text().as_deref(), Some("Zé \"x\"\n"));
        let group = Variable::from_json(&json!({
            "evaluateName": "Pedido", "name": "Static members", "variablesReference": 4
        }));
        assert_eq!((group.name.as_str(), group.expression), ("Membros estáticos", None));
    }

    #[test]
    fn knows_which_values_are_collections() {
        let of = |kind: &str| Variable { kind: kind.into(), reference: 1, ..Default::default() };
        assert!(of("int[]").is_collection());
        assert!(of("System.Collections.Generic.List<Item>").is_collection());
        assert!(of("System.Collections.Generic.Dictionary<string, int>").is_collection());
        assert!(!of("Pedido").is_collection());
        assert!(!of("Lista.Pedido").is_collection());
        assert!(!Variable { reference: 0, ..of("int[]") }.is_collection());
    }

    #[test]
    fn tells_an_assignment_from_a_comparison() {
        assert_eq!(assignment("total = 3"), Some(("total", "3")));
        assert_eq!(assignment("a[b == 1] = \"x=y\""), Some(("a[b == 1]", "\"x=y\"")));
        for text in ["a == 3", "a != 3", "a <= 3", "f(x = 1)", "\"a=b\"", "a += 1", "x => 1", "= 1"]
        {
            assert_eq!(assignment(text), None, "{text}");
        }
    }

    #[test]
    fn a_failure_is_not_a_value() {
        let failed = Variable::failed("x", "error: 0x80004005");
        assert!(failed.is_error());
        assert!(!Variable::from_evaluation("x", &json!({"result": "1", "type": "int"})).is_error());
        assert_eq!(literal("decimal", " 7.5 "), "7.5m");
        assert_eq!(literal("decimal", "7m"), "7m");
        assert_eq!(literal("int", "7"), "7");
    }

    #[test]
    fn explains_what_the_debugger_says() {
        let missing = "error: The name 'abc' does not exist in the current context";
        assert_eq!(explain(missing), "O nome 'abc' não existe no contexto atual");
        assert_eq!(
            explain("'pedido.Id' cannot be assigned to"),
            "'pedido.Id' não pode ser alterado"
        );
        assert!(explain("error: 0x80004005").starts_with("O depurador"));
        assert_eq!(explain("Fechado"), "Fechado");
    }
}
