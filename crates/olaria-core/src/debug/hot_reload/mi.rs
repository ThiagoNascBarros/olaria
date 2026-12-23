//! The MI protocol of `netcoredbg`, the only one where it applies changes to the code.

use serde_json::{Map, Value};

/// A line from the debugger.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// The answer to a command: its number, how it went and the values.
    Answer { number: u64, state: String, values: Value },
    /// Something that happened: `stopped`, `library-loaded`...
    Event { name: String, values: Value },
}

pub fn parse(line: &str) -> Option<Line> {
    let digits = line.find(|letter: char| !letter.is_ascii_digit())?;
    let (number, rest) = line.split_at(digits);
    let (mark, rest) = rest.split_at_checked(1)?;
    let (name, values) = rest.split_once(',').unwrap_or((rest, ""));
    let values = Value::Object(Reader(values).pairs());
    let name = name.to_owned();
    match mark {
        "^" => Some(Line::Answer { number: number.parse().ok()?, state: name, values }),
        "*" | "=" => Some(Line::Event { name, values }),
        _ => None,
    }
}

/// An argument with spaces, quotes or anything else.
pub fn quote(text: &str) -> String {
    // The debugger reads one line at a time.
    let text = text.replace(['\r', '\n'], " ");
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Reads `name="value",list=[...],group={...}`.
struct Reader<'a>(&'a str);

impl Reader<'_> {
    fn eat(&mut self, letter: char) -> bool {
        let rest = self.0.strip_prefix(letter);
        self.0 = rest.unwrap_or(self.0);
        rest.is_some()
    }

    fn pairs(&mut self) -> Map<String, Value> {
        let mut pairs = Map::new();
        while let Some((name, rest)) = self.0.split_once('=') {
            self.0 = rest;
            let Some(value) = self.value() else { break };
            pairs.insert(name.to_owned(), value);
            if !self.eat(',') {
                break;
            }
        }
        pairs
    }

    fn value(&mut self) -> Option<Value> {
        if self.eat('"') {
            return Some(Value::String(self.text()));
        }
        if self.eat('{') {
            let pairs = self.pairs();
            self.eat('}');
            return Some(Value::Object(pairs));
        }
        if !self.eat('[') {
            return None;
        }
        let mut items = Vec::new();
        while !self.eat(']') && !self.0.is_empty() {
            // `frame={...}` inside a list: the name says nothing.
            if !self.0.starts_with(['"', '{', '[']) {
                self.0 = self.0.split_once('=').map_or("", |(_, rest)| rest);
            }
            items.push(self.value()?);
            self.eat(',');
        }
        Some(Value::Array(items))
    }

    /// The rest of a text, after the first quote.
    fn text(&mut self) -> String {
        let mut text = String::new();
        let mut letters = self.0.char_indices();
        while let Some((at, letter)) = letters.next() {
            match letter {
                '"' => {
                    self.0 = self.0.get(at + 1..).unwrap_or_default();
                    return text;
                }
                '\\' => match letters.next().map(|(_, letter)| letter) {
                    Some('n') => text.push('\n'),
                    Some('r') => text.push('\r'),
                    Some('t') => text.push('\t'),
                    Some('0') => text.push('\0'),
                    Some(letter) => text.push(letter),
                    None => {}
                },
                letter => text.push(letter),
            }
        }
        self.0 = "";
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_answers_and_events() {
        let answer =
            r#"7^done,stack=[frame={level="0",line="13"},frame={level="1",func="A.B()"}],more="0""#;
        assert_eq!(
            parse(answer),
            Some(Line::Answer {
                number: 7,
                state: "done".into(),
                values: json!({"stack": [{"level": "0", "line": "13"}, {"level": "1", "func": "A.B()"}], "more": "0"}),
            })
        );
        let event =
            r#"*stopped,reason="exception-received",exception="não \"abriu\"\n\\x",frame={}"#;
        let values =
            json!({"reason": "exception-received", "exception": "não \"abriu\"\n\\x", "frame": {}});
        assert_eq!(parse(event), Some(Line::Event { name: "stopped".into(), values }));
        assert_eq!(
            parse("12^running"),
            Some(Line::Answer { number: 12, state: "running".into(), values: json!({}) })
        );
        assert_eq!(parse("(gdb)"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn arguments_keep_quotes() {
        assert_eq!(quote(r#"nome == "a\b""#), r#""nome == \"a\\b\"""#);
    }
}
