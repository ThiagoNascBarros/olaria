//! Small evaluator for the conditions of `template.json` (`isEnabled`, computed symbols).
//!
//! Supports `==`, `!=`, `&&`, `||`, `!`, parentheses, quoted strings and bare words. Anything
//! else gives `None`, and the caller treats the control as enabled: an evaluator error must never
//! hide an option.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Bool(bool),
    Text(String),
}

impl Value {
    fn truth(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            Self::Text(text) if text.eq_ignore_ascii_case("true") => Some(true),
            Self::Text(text) if text.eq_ignore_ascii_case("false") => Some(false),
            Self::Text(_) => None,
        }
    }

    fn text(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::Text(text) => text.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Word(String),
    Quoted(String),
    Equal,
    NotEqual,
    And,
    Or,
    Not,
    Open,
    Close,
}

fn tokenize(text: &str) -> Option<Vec<Token>> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let letter = chars[at];
        let next = chars.get(at + 1).copied();
        let (token, size) = match (letter, next) {
            (c, _) if c.is_whitespace() => {
                at += 1;
                continue;
            }
            ('=', Some('=')) => (Token::Equal, 2),
            ('!', Some('=')) => (Token::NotEqual, 2),
            ('&', Some('&')) => (Token::And, 2),
            ('|', Some('|')) => (Token::Or, 2),
            ('!', _) => (Token::Not, 1),
            ('(', _) => (Token::Open, 1),
            (')', _) => (Token::Close, 1),
            ('"' | '\'', _) => {
                let end = (at + 1..chars.len()).find(|&end| chars[end] == letter)?;
                (Token::Quoted(chars[at + 1..end].iter().collect()), end + 1 - at)
            }
            (c, _) if is_word(c) => {
                let end =
                    (at..chars.len()).find(|&end| !is_word(chars[end])).unwrap_or(chars.len());
                (Token::Word(chars[at..end].iter().collect()), end - at)
            }
            _ => return None,
        };
        tokens.push(token);
        at += size;
    }
    Some(tokens)
}

fn is_word(letter: char) -> bool {
    letter.is_alphanumeric() || matches!(letter, '_' | '.' | '-' | '+' | '#')
}

struct Parser<'a> {
    tokens: Vec<Token>,
    at: usize,
    lookup: &'a dyn Fn(&str) -> Option<Value>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn eat(&mut self, token: &Token) -> bool {
        let found = self.peek() == Some(token);
        self.at += usize::from(found);
        found
    }

    fn or(&mut self) -> Option<Value> {
        let mut value = self.and()?;
        while self.eat(&Token::Or) {
            let right = self.and()?;
            value = Value::Bool(value.truth()? || right.truth()?);
        }
        Some(value)
    }

    fn and(&mut self) -> Option<Value> {
        let mut value = self.comparison()?;
        while self.eat(&Token::And) {
            let right = self.comparison()?;
            value = Value::Bool(value.truth()? && right.truth()?);
        }
        Some(value)
    }

    fn comparison(&mut self) -> Option<Value> {
        let left = self.unary()?;
        let equal = match self.peek() {
            Some(Token::Equal) => true,
            Some(Token::NotEqual) => false,
            _ => return Some(left),
        };
        self.at += 1;
        let right = self.unary()?;
        let same = left.text().eq_ignore_ascii_case(&right.text());
        Some(Value::Bool(same == equal))
    }

    fn unary(&mut self) -> Option<Value> {
        if self.eat(&Token::Not) {
            return Some(Value::Bool(!self.unary()?.truth()?));
        }
        match self.tokens.get(self.at).cloned()? {
            Token::Open => {
                self.at += 1;
                let value = self.or()?;
                self.eat(&Token::Close).then_some(value)
            }
            Token::Quoted(text) => {
                self.at += 1;
                Some(Value::Text(text))
            }
            Token::Word(word) => {
                self.at += 1;
                Some(match word.to_ascii_lowercase().as_str() {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    // An unknown word is a literal, as in `TestRunner == Microsoft.Testing.Platform`.
                    _ => (self.lookup)(&word).unwrap_or(Value::Text(word)),
                })
            }
            _ => None,
        }
    }
}

/// Value of `expression`, or `None` if it cannot be read.
pub fn evaluate(expression: &str, lookup: &dyn Fn(&str) -> Option<Value>) -> Option<Value> {
    let mut parser = Parser { tokens: tokenize(expression)?, at: 0, lookup };
    let value = parser.or()?;
    (parser.at == parser.tokens.len()).then_some(value)
}

/// Whether `expression` holds. `None` if it cannot be read or does not give true or false.
pub fn holds(expression: &str, lookup: &dyn Fn(&str) -> Option<Value>) -> Option<bool> {
    evaluate(expression, lookup)?.truth()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(name: &str) -> Option<Value> {
        match name {
            "auth" => Some(Value::Text("None".into())),
            "UseMSTestSdk" => Some(Value::Bool(true)),
            "TestRunner" => Some(Value::Text("Microsoft.Testing.Platform".into())),
            "NoHttps" => Some(Value::Bool(false)),
            _ => None,
        }
    }

    fn check(expression: &str) -> Option<bool> {
        holds(expression, &lookup)
    }

    #[test]
    fn compares_quoted_strings_ignoring_case() {
        assert_eq!(check(r#"(auth == "None")"#), Some(true));
        assert_eq!(check(r#"auth != 'none'"#), Some(false));
    }

    #[test]
    fn bare_words_that_are_not_symbols_are_literals() {
        assert_eq!(check("UseMSTestSdk && (TestRunner == Microsoft.Testing.Platform)"), Some(true));
        assert_eq!(check("TestRunner == VSTest"), Some(false));
    }

    #[test]
    fn combines_with_precedence_and_negation() {
        assert_eq!(check("!NoHttps || UseMSTestSdk && NoHttps"), Some(true));
        assert_eq!(check("!(UseMSTestSdk && !NoHttps)"), Some(false));
        assert_eq!(check("true && !false"), Some(true));
    }

    #[test]
    fn unknown_or_broken_expressions_give_none() {
        assert_eq!(check("Unknown"), None);
        assert_eq!(check("(auth == \"None\""), None);
        assert_eq!(check("auth >= 3"), None);
        assert_eq!(check("auth == \"None\" extra"), None);
        assert_eq!(check(""), None);
    }
}
