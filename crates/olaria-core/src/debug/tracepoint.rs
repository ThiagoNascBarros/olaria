//! Messages of the breakpoints: `Item {item.Nome} em $FUNCTION`.

use super::hit_rules::Place;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Text(String),
    Expression(String),
}

/// A message, ready to be filled at each hit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message(Vec<Piece>);

impl Message {
    /// `\{` is a brace that does not start an expression.
    pub fn parse(text: &str) -> Self {
        let mut pieces = Vec::new();
        let mut plain = String::new();
        let mut rest = text;
        while let Some(at) = rest.find(['{', '\\']) {
            plain.push_str(&rest[..at]);
            rest = &rest[at..];
            if let Some(brace) = ["\\{", "\\}", "\\\\"].into_iter().find(|it| rest.starts_with(it))
            {
                plain.push_str(&brace[1..]);
                rest = &rest[2..];
            } else if let Some(end) = closing(rest) {
                pieces.push(Piece::Text(std::mem::take(&mut plain)));
                pieces.push(Piece::Expression(rest[1..end].trim().to_owned()));
                rest = &rest[end + 1..];
            } else {
                plain.push_str(&rest[..1]);
                rest = &rest[1..];
            }
        }
        plain.push_str(rest);
        pieces.push(Piece::Text(plain));
        pieces.retain(|piece| !matches!(piece, Piece::Text(text) if text.is_empty()));
        Self(pieces)
    }

    /// The expressions to evaluate, in order.
    pub fn expressions(&self) -> Vec<String> {
        let expression = |piece: &Piece| match piece {
            Piece::Expression(expression) => Some(expression.clone()),
            Piece::Text(_) => None,
        };
        self.0.iter().filter_map(expression).collect()
    }

    /// The message with the values of the expressions, in the same order.
    pub fn fill(&self, values: &[String], place: &Place) -> String {
        let mut values = values.iter();
        let piece = |piece: &Piece| match piece {
            Piece::Expression(_) => values.next().cloned().unwrap_or_default(),
            Piece::Text(text) => keywords(text, place),
        };
        self.0.iter().map(piece).collect()
    }
}

/// Where the expression that opens at the start of `text` closes.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0;
    for (at, letter) in text.char_indices() {
        match letter {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(at);
        }
    }
    None
}

/// Replaces `$FUNCTION` and the others of Visual Studio.
fn keywords(text: &str, place: &Place) -> String {
    let call = |index: usize| place.calls.get(index).cloned().unwrap_or_default();
    let mut filled = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        filled.push_str(&rest[..at]);
        rest = &rest[at..];
        let is_name = |letter: char| letter.is_ascii_uppercase();
        let end = rest[1..].find(|letter| !is_name(letter)).map_or(rest.len(), |end| end + 1);
        let word = &rest[..end];
        filled.push_str(&match word {
            "$FUNCTION" => call(0),
            "$CALLER" => call(1),
            "$CALLSTACK" => place.calls.join("\n"),
            "$TID" => place.thread.to_string(),
            "$TNAME" => place.thread_name.clone(),
            "$PID" => place.process.to_string(),
            "$PNAME" => place.process_name.clone(),
            _ => word.to_owned(),
        });
        rest = &rest[end..];
    }
    filled + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_expressions_and_keywords() {
        let place = Place {
            thread: 12,
            thread_name: "Main Thread".into(),
            process: 9,
            process_name: "Loja".into(),
            calls: vec!["Loja.Somar(int)".into(), "Program.Main()".into()],
        };
        let message = Message::parse(
            r"Item {item.Nome} \{{ mapa[new { a = 1 }] }\} $FUNCTION de $CALLER, $TID $TNAME $PID/$PNAME $NADA$",
        );
        assert_eq!(message.expressions(), ["item.Nome", "mapa[new { a = 1 }]"]);
        assert_eq!(
            message.fill(&["Tijolo".into(), "$TID".into()], &place),
            "Item Tijolo {$TID} Loja.Somar(int) de Program.Main(), 12 Main Thread 9/Loja $NADA$"
        );
        assert_eq!(
            Message::parse("$CALLSTACK").fill(&[], &place),
            "Loja.Somar(int)\nProgram.Main()"
        );
    }

    #[test]
    fn a_brace_left_open_is_text() {
        let message = Message::parse("a {b");
        assert!(message.expressions().is_empty());
        assert_eq!(message.fill(&[], &Place::default()), "a {b");
    }
}
