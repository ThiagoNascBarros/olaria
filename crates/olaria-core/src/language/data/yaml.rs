//! YAML read with positions (`saphyr-parser`), as the same values JSON gives, so the schema
//! checks both; and the cursor's place by indentation, for completions.

use saphyr_parser::{Event, Parser, ScalarStyle, Span};

use super::{DataProblem, Member, Node, Place, Segment, Slot, Value, word_at};

/// Character positions of the parser to byte offsets of the text.
struct Offsets(Vec<usize>);

impl Offsets {
    fn new(text: &str) -> Self {
        let mut offsets: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        offsets.push(text.len());
        Self(offsets)
    }

    fn byte(&self, char_index: usize) -> usize {
        self.0.get(char_index).copied().unwrap_or_else(|| self.0.last().copied().unwrap_or(0))
    }

    fn range(&self, span: &Span) -> std::ops::Range<usize> {
        self.byte(span.start.index())..self.byte(span.end.index())
    }
}

enum Building {
    Sequence(usize, Vec<Node>),
    Mapping(usize, Vec<Member>, Option<(String, std::ops::Range<usize>)>),
}

fn scalar(text: &str, style: ScalarStyle) -> Value {
    if style != ScalarStyle::Plain {
        return Value::String(text.to_owned());
    }
    match text {
        "" | "~" | "null" | "Null" | "NULL" => Value::Null,
        "true" | "True" | "TRUE" => Value::Bool(true),
        "false" | "False" | "FALSE" => Value::Bool(false),
        _ => match text.parse::<f64>() {
            Ok(number) if !text.starts_with('+') && text != "." => Value::Number(number),
            _ => Value::String(text.to_owned()),
        },
    }
}

/// Reads the first document of `text`. The parser stops at the first syntax error.
pub fn parse(text: &str) -> (Option<Node>, Vec<DataProblem>) {
    let offsets = Offsets::new(text);
    let mut problems = Vec::new();
    let mut stack: Vec<Building> = Vec::new();
    let mut root = None;
    let mut anchors: std::collections::HashMap<usize, Value> = Default::default();
    for event in Parser::new_from_str(text) {
        let (event, span) = match event {
            Ok(event) => event,
            Err(error) => {
                let at = offsets.byte(error.marker().index());
                let end = text[at..].chars().next().map_or(at, |c| at + c.len_utf8());
                problems.push(DataProblem::error(
                    at..end,
                    format!("Erro de sintaxe do YAML: {}.", error.info()),
                ));
                break;
            }
        };
        let range = offsets.range(&span);
        let node = match event {
            Event::Scalar(value, style, anchor, _) => {
                let value = scalar(&value, style);
                if anchor > 0 {
                    anchors.insert(anchor, value.clone());
                }
                Node { span: range, value }
            }
            Event::Alias(anchor) => {
                Node { span: range, value: anchors.get(&anchor).cloned().unwrap_or(Value::Null) }
            }
            Event::SequenceStart(..) => {
                stack.push(Building::Sequence(range.start, Vec::new()));
                continue;
            }
            Event::MappingStart(..) => {
                stack.push(Building::Mapping(range.start, Vec::new(), None));
                continue;
            }
            Event::SequenceEnd => match stack.pop() {
                Some(Building::Sequence(start, items)) => {
                    Node { span: start..range.end.max(start), value: Value::Array(items) }
                }
                _ => continue,
            },
            Event::MappingEnd => match stack.pop() {
                Some(Building::Mapping(start, members, _)) => {
                    Node { span: start..range.end.max(start), value: Value::Object(members) }
                }
                _ => continue,
            },
            Event::DocumentEnd if root.is_some() => break,
            _ => continue,
        };
        match stack.last_mut() {
            None => root = Some(node),
            Some(Building::Sequence(_, items)) => items.push(node),
            Some(Building::Mapping(_, members, key)) => match key.take() {
                None => {
                    let name = match &node.value {
                        Value::String(text) => text.clone(),
                        Value::Number(number) => number.to_string(),
                        Value::Bool(value) => value.to_string(),
                        _ => text[node.span.clone()].to_owned(),
                    };
                    if members.iter().any(|member| member.key == name) {
                        problems.push(DataProblem::error(
                            node.span.clone(),
                            format!("A chave \"{name}\" está repetida."),
                        ));
                    }
                    *key = Some((name, node.span));
                }
                Some((name, key_span)) => members.push(Member { key: name, key_span, value: node }),
            },
        }
    }
    (root, problems)
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// The key of a `key: value` line, without the `- ` of a list item.
fn key_of(line: &str) -> Option<&str> {
    let line = line.trim_start().trim_start_matches("- ").trim_start();
    let (key, _) = line.split_once(':')?;
    let key = key.trim().trim_matches(['"', '\'']);
    (!key.is_empty() && !key.starts_with('#')).then_some(key)
}

/// Where the cursor at `offset` is, by the indentation of the lines above.
pub fn place_at(text: &str, offset: usize) -> Place {
    let line_start = text[..offset].rfind('\n').map_or(0, |at| at + 1);
    let line_end = text[offset..].find('\n').map_or(text.len(), |at| offset + at);
    let before = &text[line_start..offset];
    let lines: Vec<&str> = text[..line_start].lines().collect();
    // In a list item, the item's own keys are one level deeper than the dash.
    let content = before.trim_start();
    let item = content.starts_with("- ");
    let column = indent_of(before) + if item { 2 } else { 0 };
    let mut path = Vec::new();
    let mut level = column;
    let mut siblings = Vec::new();
    for line in lines.iter().rev() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let indent = indent_of(line);
        let dash = line.trim_start().starts_with("- ");
        let content_indent = indent + if dash { 2 } else { 0 };
        if path.is_empty()
            && content_indent == column
            && let Some(key) = key_of(line)
        {
            siblings.push(key.to_owned());
        }
        // The list item the cursor is in.
        if dash && content_indent == level {
            path.push(Segment::Index(0));
            level = indent;
            continue;
        }
        if indent < level {
            if let Some(key) = key_of(line) {
                // Bottom-up: the key, then the list item that holds it.
                path.push(Segment::Key(key.to_owned()));
                if dash {
                    path.push(Segment::Index(0));
                }
            }
            level = indent;
            if level == 0 {
                break;
            }
        }
    }
    path.reverse();
    if item {
        path.push(Segment::Index(0));
    }
    let after_colon = content.trim_start_matches("- ").split_once(':');
    match after_colon {
        Some((key, rest)) if !rest.contains('#') => {
            path.push(Segment::Key(key.trim().trim_matches(['"', '\'']).to_owned()));
            let replace = word_at(text, offset);
            Place { path, slot: Slot::Value, existing: Vec::new(), replace }
        }
        _ => {
            // The keys after the cursor, at the same indentation, count too.
            for line in text[line_end..].lines().skip(1) {
                if line.trim().is_empty() {
                    continue;
                }
                let indent = indent_of(line);
                if indent < column {
                    break;
                }
                if indent == column
                    && let Some(key) = key_of(line)
                {
                    siblings.push(key.to_owned());
                }
            }
            let replace = word_at(text, offset);
            Place { path, slot: Slot::Key, existing: siblings, replace }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::data::{json::find, schemas};

    #[test]
    fn reads_values_with_positions() {
        let text = "nome: CI\non:\n  push:\n    branches: [main]\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - run: cargo test\n";
        let (root, problems) = parse(text);
        assert!(problems.is_empty(), "{problems:?}");
        let root = root.unwrap();
        let path = [
            Segment::Key("jobs".into()),
            Segment::Key("build".into()),
            Segment::Key("steps".into()),
            Segment::Index(1),
            Segment::Key("run".into()),
        ];
        let node = find(&root, &path).unwrap();
        assert_eq!(node.value, Value::String("cargo test".into()));
        assert_eq!(&text[node.span.clone()], "cargo test");
    }

    #[test]
    fn syntax_errors_and_repeated_keys() {
        let (_, problems) = parse("a: 1\n\tb: 2\n");
        assert!(problems[0].message.starts_with("Erro de sintaxe do YAML"), "{problems:?}");
        let (_, problems) = parse("a: 1\na: 2\n");
        assert_eq!(problems[0].message, "A chave \"a\" está repetida.");
    }

    #[test]
    fn places_by_indentation() {
        let text = "jobs:\n  build:\n    runs-on: ubuntu-latest\n    \n";
        let place = place_at(text, text.len() - 1);
        assert_eq!(place.path, [Segment::Key("jobs".into()), Segment::Key("build".into())]);
        assert_eq!(place.slot, Slot::Key);
        assert_eq!(place.existing, ["runs-on"]);
        let text = "jobs:\n  build:\n    runs-on: ubu";
        let place = place_at(text, text.len());
        assert_eq!(place.slot, Slot::Value);
        assert_eq!(place.path.last(), Some(&Segment::Key("runs-on".into())));
        assert_eq!(&text[place.replace], "ubu");
        let text = "jobs:\n  build:\n    steps:\n      - na";
        let place = place_at(text, text.len());
        assert_eq!(
            place.path,
            [
                Segment::Key("jobs".into()),
                Segment::Key("build".into()),
                Segment::Key("steps".into()),
                Segment::Index(0)
            ]
        );
    }

    #[test]
    fn workflow_checked_by_the_embedded_schema() {
        let schema = schemas::for_file(std::path::Path::new("/r/.github/workflows/ci.yml"))
            .unwrap()
            .schema();
        let good = "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cargo test\n";
        let (root, _) = parse(good);
        assert_eq!(schema.validate(&root.unwrap()), []);
        let bad = "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    stepz:\n      - run: cargo test\n";
        let (root, _) = parse(bad);
        let problems = schema.validate(&root.unwrap());
        assert!(!problems.is_empty());
        let keys = schema.properties(
            &[Segment::Key("jobs".into()), Segment::Key("build".into())],
            &[],
            false,
        );
        assert!(keys.iter().any(|item| item.insert == "runs-on: "));
    }
}
