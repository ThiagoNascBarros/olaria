//! "Informações de Parâmetro": what `textDocument/signatureHelp` answers, ready to be drawn.

use std::ops::Range;

use serde::Deserialize;
use serde_json::Value;

/// One overload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub label: String,
    /// Bytes of `label` with the parameter being typed, type included.
    pub active: Option<Range<usize>>,
    pub documentation: Option<String>,
    /// Name and documentation of the parameter being typed.
    pub parameter: Option<(String, String)>,
}

/// The overloads of a call, and the one to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureHelp {
    pub signatures: Vec<Signature>,
    pub selected: usize,
}

impl SignatureHelp {
    /// `None` when the server answers that there is no call at the cursor.
    pub fn parse(response: &Value) -> Option<Self> {
        let help = Option::<Help>::deserialize(response).ok().flatten()?;
        let active = help.active_parameter;
        let signatures: Vec<_> =
            help.signatures.into_iter().map(|signature| signature.read(active)).collect();
        if signatures.is_empty() {
            return None;
        }
        let selected = help.active_signature.filter(|index| *index < signatures.len());
        Some(Self { signatures, selected: selected.unwrap_or(0) })
    }

    pub fn current(&self) -> &Signature {
        &self.signatures[self.selected]
    }

    /// The next or previous overload, going around.
    pub fn step(&mut self, forward: bool) {
        let count = self.signatures.len();
        self.selected = (self.selected + if forward { 1 } else { count - 1 }) % count;
    }

    /// Keeps the overload the user chose with the arrows while they type the same call.
    pub fn keep_choice(&mut self, before: &Self) {
        let labels = |help: &Self| -> Vec<String> {
            help.signatures.iter().map(|signature| signature.label.clone()).collect()
        };
        if labels(self) == labels(before) {
            self.selected = before.selected;
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Help {
    signatures: Vec<RawSignature>,
    active_signature: Option<usize>,
    active_parameter: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSignature {
    label: String,
    documentation: Option<Text>,
    #[serde(default)]
    parameters: Vec<RawParameter>,
    active_parameter: Option<usize>,
}

#[derive(Deserialize)]
struct RawParameter {
    label: ParameterLabel,
    documentation: Option<Text>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ParameterLabel {
    Name(String),
    /// UTF-16 units of the signature.
    Units(usize, usize),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Text {
    Plain(String),
    Markup { value: String },
}

impl Text {
    fn read(self) -> Option<String> {
        let (Self::Plain(text) | Self::Markup { value: text }) = self;
        Some(text).filter(|text| !text.trim().is_empty())
    }
}

impl RawSignature {
    fn read(self, active: Option<usize>) -> Signature {
        let Self { label, documentation, mut parameters, active_parameter } = self;
        let last = parameters.len().checked_sub(1);
        let index = active_parameter.or(active).unwrap_or(0);
        // Every argument past the last parameter belongs to a `params` one.
        let index = match last {
            Some(last) if index > last && takes_any_number(&label, &parameters) => Some(last),
            _ => Some(index).filter(|index| last.is_some_and(|last| *index <= last)),
        };
        let range = index.and_then(|index| parameter_range(&label, &parameters, index));
        let parameter = index.and_then(|index| {
            let parameter = parameters.swap_remove(index);
            let name = match parameter.label {
                ParameterLabel::Name(name) => name,
                ParameterLabel::Units(..) => {
                    range.clone().map(|range| label[range].to_owned()).unwrap_or_default()
                }
            };
            Some((name, parameter.documentation?.read()?))
        });
        Signature {
            documentation: documentation.and_then(Text::read),
            active: range,
            parameter,
            label,
        }
    }
}

fn takes_any_number(label: &str, parameters: &[RawParameter]) -> bool {
    let last = parameters.len().checked_sub(1);
    let range = last.and_then(|last| parameter_range(label, parameters, last));
    range.is_some_and(|range| label[range].starts_with("params "))
}

fn parameter_range(label: &str, parameters: &[RawParameter], index: usize) -> Option<Range<usize>> {
    match &parameters.get(index)?.label {
        ParameterLabel::Units(start, end) => {
            Some(byte_offset(label, *start)..byte_offset(label, *end))
                .filter(|range| range.start < range.end)
        }
        ParameterLabel::Name(_) => {
            let names: Vec<&str> = parameters
                .iter()
                .filter_map(|parameter| match &parameter.label {
                    ParameterLabel::Name(name) => Some(name.as_str()),
                    ParameterLabel::Units(..) => None,
                })
                .collect();
            // The list of parameters is the last one: tuples and generics come before it.
            let lists = lists(label);
            let list = lists.into_iter().rev().find(|list| {
                list.len() == names.len()
                    && list
                        .iter()
                        .zip(&names)
                        .all(|(piece, name)| label[piece.clone()].contains(name))
            })?;
            list.get(index).cloned()
        }
    }
}

fn byte_offset(text: &str, units: usize) -> usize {
    let mut seen = 0;
    for (at, c) in text.char_indices() {
        if seen >= units {
            return at;
        }
        seen += c.len_utf16();
    }
    text.len()
}

/// The pieces between commas of each outer pair of brackets, in order.
fn lists(label: &str) -> Vec<Vec<Range<usize>>> {
    let (mut lists, mut pieces) = (Vec::new(), Vec::new());
    let (mut depth, mut start) = (0usize, 0);
    for (at, c) in label.char_indices() {
        match c {
            '(' | '[' | '<' => {
                depth += 1;
                if depth == 1 {
                    start = at + 1;
                }
            }
            ')' | ']' | '>' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    pieces.push(trimmed(label, start..at));
                    lists.push(std::mem::take(&mut pieces));
                }
            }
            ',' if depth == 1 => {
                pieces.push(trimmed(label, start..at));
                start = at + 1;
            }
            _ => {}
        }
    }
    lists
}

fn trimmed(text: &str, range: Range<usize>) -> Range<usize> {
    let piece = &text[range.clone()];
    let start = range.start + piece.len() - piece.trim_start().len();
    start..(start + piece.trim().len())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// What Roslyn 5.13 answers inside `pedido.Somar(10m, |)`.
    fn roslyn() -> Value {
        json!({
            "signatures": [
                {
                    "label": "decimal Pedido.Somar(decimal valor)",
                    "documentation": {"kind": "plaintext", "value": "Soma um valor ao pedido."},
                    "parameters": [
                        {"label": "valor", "documentation": {"kind": "plaintext", "value": "Quanto somar."}}
                    ]
                },
                {
                    "label": "decimal Pedido.Somar(decimal valor, bool desconto)",
                    "documentation": {"kind": "plaintext", "value": "Soma com desconto."},
                    "parameters": [
                        {"label": "valor", "documentation": {"kind": "plaintext", "value": "Quanto somar."}},
                        {"label": "desconto", "documentation": {"kind": "plaintext", "value": "Se aplica desconto."}}
                    ]
                }
            ],
            "activeSignature": 1,
            "activeParameter": 1
        })
    }

    fn active(label: &str, parameters: &[&str], index: usize) -> Option<String> {
        let parameters: Vec<_> = parameters.iter().map(|name| json!({"label": name})).collect();
        let help = SignatureHelp::parse(&json!({
            "signatures": [{"label": label, "parameters": parameters}],
            "activeParameter": index,
        }))
        .unwrap();
        let signature = help.current();
        signature.active.clone().map(|range| signature.label[range].to_owned())
    }

    #[test]
    fn the_parameter_being_typed_is_marked_with_its_type() {
        let help = SignatureHelp::parse(&roslyn()).unwrap();
        assert_eq!((help.signatures.len(), help.selected), (2, 1));
        let current = help.current();
        assert_eq!(&current.label[current.active.clone().unwrap()], "bool desconto");
        assert_eq!(current.documentation.as_deref(), Some("Soma com desconto."));
        let parameter = current.parameter.clone().unwrap();
        assert_eq!(parameter, ("desconto".to_owned(), "Se aplica desconto.".to_owned()));
        // The first overload has no second parameter.
        assert_eq!(help.signatures[0].active, None);
        assert_eq!(help.signatures[0].parameter, None);
    }

    #[test]
    fn commas_inside_types_and_tuples_do_not_split_a_parameter() {
        let label = "(int, int) Loja.Par(Dictionary<string, int> mapa, (int a, int b) par)";
        assert_eq!(active(label, &["mapa", "par"], 0).unwrap(), "Dictionary<string, int> mapa");
        assert_eq!(active(label, &["mapa", "par"], 1).unwrap(), "(int a, int b) par");
        assert_eq!(
            active("class Dictionary<TKey, TValue>", &["TKey", "TValue"], 1).unwrap(),
            "TValue"
        );
        assert_eq!(active("int List<int>[int index]", &["index"], 0).unwrap(), "int index");
    }

    #[test]
    fn a_params_array_stays_marked_for_every_argument() {
        let label = "string string.Format(string format, params object[] args)";
        assert_eq!(active(label, &["format", "args"], 5).unwrap(), "params object[] args");
        assert_eq!(active("void A(int x)", &["x"], 3), None);
    }

    #[test]
    fn labels_can_be_utf16_offsets() {
        let help = SignatureHelp::parse(&json!({
            "signatures": [{"label": "ação(😀 a, int b)", "parameters": [
                {"label": [5, 9]}, {"label": [11, 16]},
            ], "activeParameter": 1}],
        }))
        .unwrap();
        let current = help.current();
        assert_eq!(&current.label[current.active.clone().unwrap()], "int b");
    }

    #[test]
    fn no_call_means_no_help() {
        assert_eq!(SignatureHelp::parse(&Value::Null), None);
        assert_eq!(SignatureHelp::parse(&json!({"signatures": []})), None);
        let out_of_range = json!({"signatures": [{"label": "void A()"}], "activeSignature": 7});
        assert_eq!(SignatureHelp::parse(&out_of_range).unwrap().selected, 0);
    }

    #[test]
    fn the_arrows_go_around_and_the_choice_survives_typing() {
        let mut help = SignatureHelp::parse(&roslyn()).unwrap();
        help.step(true);
        assert_eq!(help.selected, 0);
        help.step(false);
        assert_eq!(help.selected, 1);
        help.step(true);

        let mut typed = SignatureHelp::parse(&roslyn()).unwrap();
        typed.keep_choice(&help);
        assert_eq!(typed.selected, 0);
        let mut other =
            SignatureHelp::parse(&json!({"signatures": [{"label": "void A()"}]})).unwrap();
        other.keep_choice(&help);
        assert_eq!(other.selected, 0);
    }
}
