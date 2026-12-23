//! JSON read with positions and errors that do not stop at the first, the cursor's place for
//! completions, and formatting that keeps comments.

use std::ops::Range;

use super::{DataProblem, Member, Node, Place, Segment, Slot, Value, word_at};

/// Deeper than this, the rest is not read (as `serde_json`, against stack overflows).
const MAX_DEPTH: usize = 256;

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    OpenBrace,
    CloseBrace,
    OpenBracket,
    CloseBracket,
    Colon,
    Comma,
    String(String),
    Number(f64),
    True,
    False,
    Null,
    /// `true` for a `/* … */` comment.
    Comment(bool),
    Invalid,
}

#[derive(Debug, Clone)]
struct Token {
    kind: Kind,
    span: Range<usize>,
}

fn tokenize(text: &str, problems: &mut Vec<DataProblem>) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let kind = match bytes[at] {
            b' ' | b'\t' | b'\r' | b'\n' => {
                at += 1;
                continue;
            }
            b'{' => Kind::OpenBrace,
            b'}' => Kind::CloseBrace,
            b'[' => Kind::OpenBracket,
            b']' => Kind::CloseBracket,
            b':' => Kind::Colon,
            b',' => Kind::Comma,
            b'"' => {
                let (value, end, closed) = read_string(text, at);
                at = end;
                if !closed {
                    problems
                        .push(DataProblem::error(start..end, "Texto sem as aspas de fechamento."));
                }
                tokens.push(Token { kind: Kind::String(value), span: start..at });
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                at = text[at..].find('\n').map_or(text.len(), |end| at + end);
                tokens.push(Token { kind: Kind::Comment(false), span: start..at });
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                let end = text[at + 2..].find("*/");
                at = end.map_or(text.len(), |end| at + 2 + end + 2);
                if end.is_none() {
                    problems
                        .push(DataProblem::error(start..at, "Comentário sem o */ de fechamento."));
                }
                tokens.push(Token { kind: Kind::Comment(true), span: start..at });
                continue;
            }
            b'-' | b'0'..=b'9' => {
                let end = text[at..]
                    .find(|c: char| {
                        !(c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E'))
                    })
                    .map_or(text.len(), |end| at + end);
                at = end;
                let kind = match text[start..end].parse::<f64>() {
                    Ok(number) => Kind::Number(number),
                    Err(_) => {
                        problems.push(DataProblem::error(start..end, "Número inválido."));
                        Kind::Invalid
                    }
                };
                tokens.push(Token { kind, span: start..end });
                continue;
            }
            _ => {
                let end = text[at..]
                    .find(|c: char| !c.is_alphanumeric() && c != '_')
                    .map_or(text.len(), |end| at + end)
                    .max(at + text[at..].chars().next().map_or(1, char::len_utf8));
                at = end;
                let kind = match &text[start..end] {
                    "true" => Kind::True,
                    "false" => Kind::False,
                    "null" => Kind::Null,
                    word => {
                        problems.push(DataProblem::error(
                            start..end,
                            format!("\"{word}\" não é um valor JSON."),
                        ));
                        Kind::Invalid
                    }
                };
                tokens.push(Token { kind, span: start..end });
                continue;
            }
        };
        at += 1;
        tokens.push(Token { kind, span: start..at });
    }
    tokens
}

/// The string starting at the quote at `start`: its value, where it ends and whether it closed.
fn read_string(text: &str, start: usize) -> (String, usize, bool) {
    let mut value = String::new();
    let mut chars = text[start + 1..].char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return (value, start + 1 + at + 1, true),
            '\n' => return (value, start + 1 + at, false),
            '\\' => match chars.next() {
                Some((_, 'n')) => value.push('\n'),
                Some((_, 't')) => value.push('\t'),
                Some((_, 'r')) => value.push('\r'),
                Some((_, 'b')) => value.push('\u{8}'),
                Some((_, 'f')) => value.push('\u{c}'),
                Some((_, 'u')) => {
                    let hex: String = chars.by_ref().take(4).map(|(_, c)| c).collect();
                    let code = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32);
                    value.push(code.unwrap_or('\u{fffd}'));
                }
                Some((_, other)) => value.push(other),
                None => break,
            },
            other => value.push(other),
        }
    }
    (value, text.len(), false)
}

struct Parser<'a> {
    tokens: Vec<&'a Token>,
    at: usize,
    comments: bool,
    end: usize,
    problems: Vec<DataProblem>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at).copied()
    }

    fn next(&mut self) -> Option<&Token> {
        let token = self.tokens.get(self.at).copied();
        self.at += 1;
        token
    }

    fn here(&self) -> Range<usize> {
        self.peek().map_or(self.end..self.end, |token| token.span.clone())
    }

    fn value(&mut self, depth: usize) -> Option<Node> {
        if depth > MAX_DEPTH {
            self.problems.push(DataProblem::error(self.here(), "O JSON tem níveis demais."));
            self.at = self.tokens.len();
            return None;
        }
        let Some(token) = self.peek().cloned() else {
            self.problems.push(DataProblem::error(self.here(), "Falta um valor."));
            return None;
        };
        let value = match token.kind {
            Kind::OpenBrace => return Some(self.object(depth)),
            Kind::OpenBracket => return Some(self.array(depth)),
            Kind::String(text) => Value::String(text),
            Kind::Number(number) => Value::Number(number),
            Kind::True => Value::Bool(true),
            Kind::False => Value::Bool(false),
            Kind::Null => Value::Null,
            Kind::Invalid => Value::Null,
            _ => {
                self.problems.push(DataProblem::error(token.span, "Falta um valor."));
                return None;
            }
        };
        self.at += 1;
        Some(Node { span: token.span, value })
    }

    fn object(&mut self, depth: usize) -> Node {
        let end = self.end;
        let start = self.next().map_or(end, |token| token.span.start);
        let mut members: Vec<Member> = Vec::new();
        loop {
            let Some(token) = self.peek().cloned() else {
                self.problems
                    .push(DataProblem::error(self.end..self.end, "Falta o } de fechamento."));
                return Node { span: start..self.end, value: Value::Object(members) };
            };
            match token.kind {
                Kind::CloseBrace => {
                    self.at += 1;
                    return Node { span: start..token.span.end, value: Value::Object(members) };
                }
                Kind::String(key) => {
                    self.at += 1;
                    if members.iter().any(|member| member.key == key) {
                        self.problems.push(DataProblem::warning(
                            token.span.clone(),
                            format!("A propriedade \"{key}\" está repetida."),
                        ));
                    }
                    match self.peek().map(|token| &token.kind) {
                        Some(Kind::Colon) => self.at += 1,
                        _ => self
                            .problems
                            .push(DataProblem::error(self.here(), "Falta o : depois do nome.")),
                    }
                    if let Some(value) = self.value(depth + 1) {
                        members.push(Member { key, key_span: token.span, value });
                    }
                    if !self.separator(Kind::CloseBrace, "Falta a vírgula ou o } de fechamento.") {
                        self.skip_to(&[Kind::Comma, Kind::CloseBrace]);
                    }
                }
                _ => {
                    self.problems.push(DataProblem::error(
                        token.span,
                        "Falta o nome da propriedade, entre aspas.",
                    ));
                    self.at += 1;
                    self.skip_to(&[Kind::Comma, Kind::CloseBrace]);
                    if matches!(self.peek().map(|token| &token.kind), Some(Kind::Comma)) {
                        self.at += 1;
                    }
                }
            }
        }
    }

    fn array(&mut self, depth: usize) -> Node {
        let end = self.end;
        let start = self.next().map_or(end, |token| token.span.start);
        let mut items = Vec::new();
        loop {
            match self.peek().map(|token| (token.kind.clone(), token.span.end)) {
                None => {
                    self.problems
                        .push(DataProblem::error(self.end..self.end, "Falta o ] de fechamento."));
                    return Node { span: start..self.end, value: Value::Array(items) };
                }
                Some((Kind::CloseBracket, end)) => {
                    self.at += 1;
                    return Node { span: start..end, value: Value::Array(items) };
                }
                Some(_) => {
                    match self.value(depth + 1) {
                        Some(item) => items.push(item),
                        None => self.at += 1,
                    }
                    if !self.separator(Kind::CloseBracket, "Falta a vírgula ou o ] de fechamento.")
                    {
                        self.skip_to(&[Kind::Comma, Kind::CloseBracket]);
                    }
                }
            }
        }
    }

    /// After a member or an item: a comma, or the end of the object or array. Returns whether
    /// it was fine to go on.
    fn separator(&mut self, close: Kind, message: &str) -> bool {
        match self.peek().map(|token| (token.kind.clone(), token.span.clone())) {
            Some((Kind::Comma, span)) => {
                self.at += 1;
                let next = self.peek().map(|token| &token.kind);
                if next == Some(&close) && !self.comments {
                    self.problems
                        .push(DataProblem::error(span, "Vírgula sobrando antes do fechamento."));
                }
                true
            }
            Some((kind, _)) if kind == close => true,
            // A missing comma between two members: go on reading the next one.
            Some((Kind::String(_), span)) => {
                self.problems.push(DataProblem::error(span.start..span.start, message));
                true
            }
            Some((_, span)) => {
                self.problems.push(DataProblem::error(span, message));
                false
            }
            None => true,
        }
    }

    fn skip_to(&mut self, kinds: &[Kind]) {
        let mut depth = 0usize;
        while let Some(token) = self.peek() {
            match &token.kind {
                Kind::OpenBrace | Kind::OpenBracket => depth += 1,
                Kind::CloseBrace | Kind::CloseBracket if depth > 0 => depth -= 1,
                kind if depth == 0 && kinds.contains(kind) => return,
                _ => {}
            }
            self.at += 1;
        }
    }
}

/// Reads `text`. `comments` accepts comments and a final comma. Gives what could be read and
/// every problem found.
pub fn parse(text: &str, comments: bool) -> (Option<Node>, Vec<DataProblem>) {
    let mut problems = Vec::new();
    let tokens = tokenize(text, &mut problems);
    if !comments {
        for token in tokens.iter().filter(|token| matches!(token.kind, Kind::Comment(_))) {
            problems.push(DataProblem::error(
                token.span.clone(),
                "Este arquivo JSON não aceita comentários.",
            ));
        }
    }
    let significant: Vec<&Token> =
        tokens.iter().filter(|token| !matches!(token.kind, Kind::Comment(_))).collect();
    let mut parser = Parser { tokens: significant, at: 0, comments, end: text.len(), problems };
    if parser.peek().is_none() {
        return (None, parser.problems);
    }
    let root = parser.value(0);
    if let Some(extra) = parser.peek() {
        let span = extra.span.clone();
        parser.problems.push(DataProblem::error(span, "Texto sobrando depois do fim do JSON."));
    }
    let mut problems = parser.problems;
    problems.sort_by_key(|problem| problem.range.start);
    problems.dedup_by(|a, b| a.range.start == b.range.start);
    (root, problems)
}

/// The `$schema` key of the root object, if the file names its schema.
pub fn schema_reference(root: &Node) -> Option<&str> {
    let Value::Object(members) = &root.value else { return None };
    members.iter().find(|member| member.key == "$schema").and_then(|member| {
        match &member.value.value {
            Value::String(text) => Some(text.as_str()),
            _ => None,
        }
    })
}

/// The value at `path`, as the schema errors and hints need.
pub fn find<'a>(root: &'a Node, path: &[Segment]) -> Option<&'a Node> {
    path.iter().try_fold(root, |node, segment| match (&node.value, segment) {
        (Value::Object(members), Segment::Key(key)) => {
            members.iter().find(|member| &member.key == key).map(|member| &member.value)
        }
        (Value::Array(items), Segment::Index(ix)) => items.get(*ix),
        _ => None,
    })
}

enum Frame {
    Object { key: Option<String>, after_colon: bool, keys: Vec<String> },
    Array { index: usize },
}

/// Where the cursor at `offset` is: inside which object or array, and whether a key or a value
/// goes there.
pub fn place_at(text: &str, offset: usize) -> Option<Place> {
    let mut ignored = Vec::new();
    let tokens = tokenize(text, &mut ignored);
    let mut stack: Vec<(Frame, Option<Segment>)> = Vec::new();
    let mut inside: Option<&Token> = None;
    let mut rest = tokens.iter().enumerate();
    let mut after = tokens.len();
    for (ix, token) in rest.by_ref() {
        if token.span.start >= offset {
            after = ix;
            break;
        }
        // The cursor inside a string, or right after a word being typed.
        if token.span.end > offset || (token.span.end == offset && is_open_string(text, token)) {
            inside = Some(token);
            after = ix + 1;
            break;
        }
        if token.span.end == offset
            && matches!(
                token.kind,
                Kind::Invalid | Kind::True | Kind::False | Kind::Null | Kind::Number(_)
            )
        {
            inside = Some(token);
            after = ix + 1;
            break;
        }
        match &token.kind {
            Kind::OpenBrace | Kind::OpenBracket => {
                let segment = match stack.last_mut() {
                    Some((Frame::Object { key, .. }, _)) => key.clone().map(Segment::Key),
                    Some((Frame::Array { index }, _)) => Some(Segment::Index(*index)),
                    None => None,
                };
                let frame = match token.kind {
                    Kind::OpenBrace => {
                        Frame::Object { key: None, after_colon: false, keys: Vec::new() }
                    }
                    _ => Frame::Array { index: 0 },
                };
                stack.push((frame, segment));
            }
            Kind::CloseBrace | Kind::CloseBracket => {
                stack.pop();
            }
            Kind::String(text) => {
                if let Some((Frame::Object { key, after_colon: false, keys }, _)) = stack.last_mut()
                {
                    *key = Some(text.clone());
                    keys.push(text.clone());
                }
            }
            Kind::Colon => {
                if let Some((Frame::Object { after_colon, .. }, _)) = stack.last_mut() {
                    *after_colon = true;
                }
            }
            Kind::Comma => match stack.last_mut() {
                Some((Frame::Object { key, after_colon, .. }, _)) => {
                    *key = None;
                    *after_colon = false;
                }
                Some((Frame::Array { index }, _)) => *index += 1,
                None => {}
            },
            _ => {}
        }
    }
    let (frame, _) = stack.last()?;
    let mut path: Vec<Segment> = stack.iter().filter_map(|(_, segment)| segment.clone()).collect();
    let replace = match inside {
        Some(token) => token.span.clone(),
        None => word_at(text, offset),
    };
    let (slot, mut existing) = match frame {
        Frame::Object { key, after_colon: true, .. } => {
            path.push(Segment::Key(key.clone().unwrap_or_default()));
            (Slot::Value, Vec::new())
        }
        Frame::Object { keys, .. } => (Slot::Key, keys.clone()),
        Frame::Array { index } => {
            path.push(Segment::Index(*index));
            (Slot::Value, Vec::new())
        }
    };
    if slot == Slot::Key {
        // The keys after the cursor count too.
        existing.extend(keys_after(&tokens[after.min(tokens.len())..]));
        if let Some(Token { kind: Kind::String(typed), .. }) = inside
            && let Some(ix) = existing.iter().rposition(|key| key == typed)
        {
            existing.remove(ix);
        }
    }
    Some(Place { path, slot, existing, replace })
}

fn is_open_string(text: &str, token: &Token) -> bool {
    matches!(token.kind, Kind::String(_)) && !text[token.span.clone()].ends_with('"')
        || matches!(token.kind, Kind::String(_)) && token.span.len() == 1
}

/// The keys of the object, after the cursor, until it closes.
fn keys_after(tokens: &[Token]) -> Vec<String> {
    let mut keys = Vec::new();
    let mut depth = 0usize;
    for pair in tokens.windows(2) {
        match &pair[0].kind {
            Kind::OpenBrace | Kind::OpenBracket => depth += 1,
            Kind::CloseBrace | Kind::CloseBracket if depth == 0 => break,
            Kind::CloseBrace | Kind::CloseBracket => depth -= 1,
            Kind::String(key) if depth == 0 && pair[1].kind == Kind::Colon => {
                keys.push(key.clone())
            }
            _ => {}
        }
    }
    keys
}

/// The document formatted with `indent` per level, comments kept. `None` when it has syntax
/// errors, which formatting could make worse.
pub fn format(text: &str, comments: bool, indent: &str) -> Option<String> {
    let (_, problems) = parse(text, comments);
    if problems.iter().any(|problem| problem.severity == super::Severity::Error) {
        return None;
    }
    let mut ignored = Vec::new();
    let tokens = tokenize(text, &mut ignored);
    let mut out = String::new();
    let mut depth = 0usize;
    let newline = |out: &mut String, depth: usize| {
        while out.ends_with(' ') {
            out.pop();
        }
        out.push('\n');
        out.push_str(&indent.repeat(depth));
    };
    for (ix, token) in tokens.iter().enumerate() {
        let source = &text[token.span.clone()];
        let next = tokens[ix + 1..].iter().find(|token| !matches!(token.kind, Kind::Comment(_)));
        match token.kind {
            Kind::OpenBrace | Kind::OpenBracket => {
                out.push_str(source);
                let empty = matches!(
                    (&token.kind, next.map(|token| &token.kind)),
                    (Kind::OpenBrace, Some(Kind::CloseBrace))
                        | (Kind::OpenBracket, Some(Kind::CloseBracket))
                ) && !matches!(
                    tokens.get(ix + 1).map(|token| &token.kind),
                    Some(Kind::Comment(_))
                );
                depth += 1;
                if !empty {
                    newline(&mut out, depth);
                }
            }
            Kind::CloseBrace | Kind::CloseBracket => {
                depth = depth.saturating_sub(1);
                let previous = ix.checked_sub(1).map(|ix| &tokens[ix].kind);
                if !matches!(previous, Some(Kind::OpenBrace | Kind::OpenBracket)) {
                    newline(&mut out, depth);
                }
                out.push_str(source);
            }
            Kind::Comma => {
                out.push(',');
                // A comment on the same line stays after the comma.
                let same_line = tokens.get(ix + 1).is_some_and(|next| {
                    matches!(next.kind, Kind::Comment(_))
                        && !text[token.span.end..next.span.start].contains('\n')
                });
                if same_line {
                    out.push(' ');
                } else if !matches!(
                    next.map(|token| &token.kind),
                    Some(Kind::CloseBrace | Kind::CloseBracket)
                ) {
                    newline(&mut out, depth);
                }
            }
            Kind::Colon => out.push_str(": "),
            Kind::Comment(block) => {
                let own_line =
                    ix == 0 || text[tokens[ix - 1].span.end..token.span.start].contains('\n');
                if own_line && !out.trim_end_matches([' ', '\t']).ends_with('\n') && !out.is_empty()
                {
                    let trimmed = out.trim_end().len();
                    let at_line_start = out[..trimmed].ends_with(['{', '[', ',']) || trimmed == 0;
                    if !at_line_start {
                        newline(&mut out, depth);
                    }
                } else if !own_line && !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(source);
                let closes = matches!(
                    next.map(|token| &token.kind),
                    Some(Kind::CloseBrace | Kind::CloseBracket)
                );
                if !block || own_line {
                    if !closes {
                        newline(&mut out, depth);
                    }
                } else {
                    out.push(' ');
                }
            }
            _ => out.push_str(source),
        }
    }
    let mut out = out.trim_end().to_owned();
    out.push('\n');
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values_with_positions() {
        let text = r#"{ "a": [1, true, null], "b": { "c": "ç\u00e9" } }"#;
        let (root, problems) = parse(text, false);
        assert!(problems.is_empty(), "{problems:?}");
        let root = root.unwrap();
        let c = find(&root, &[Segment::Key("b".into()), Segment::Key("c".into())]).unwrap();
        assert_eq!(c.value, Value::String("çé".into()));
        assert_eq!(&text[c.span.clone()], r#""ç\u00e9""#);
        let a = find(&root, &[Segment::Key("a".into()), Segment::Index(1)]).unwrap();
        assert_eq!(a.value, Value::Bool(true));
    }

    #[test]
    fn several_errors_and_recovery() {
        let text = "{\n  \"a\": 1\n  \"b\": tru,\n  \"c\": [1 2],\n  \"d\": 4,\n}";
        let (root, problems) = parse(text, false);
        let messages: Vec<_> = problems.iter().map(|problem| problem.message.as_str()).collect();
        assert_eq!(
            messages,
            [
                "Falta a vírgula ou o } de fechamento.",
                "\"tru\" não é um valor JSON.",
                "Falta a vírgula ou o ] de fechamento.",
                "Vírgula sobrando antes do fechamento.",
            ]
        );
        // What comes after the errors is still read.
        let root = root.unwrap();
        assert!(find(&root, &[Segment::Key("d".into())]).is_some());
        // With comments allowed, the final comma and comments are fine.
        let (_, problems) = parse("{ // x\n \"a\": 1, }", true);
        assert!(problems.is_empty(), "{problems:?}");
        let (_, problems) = parse("{ // x\n \"a\": 1 }", false);
        assert_eq!(problems[0].message, "Este arquivo JSON não aceita comentários.");
        assert_eq!(parse("{\"a\": \"x", false).1[0].message, "Texto sem as aspas de fechamento.");
    }

    #[test]
    fn place_for_keys_and_values() {
        let text = "{\n  \"Logging\": {\n    \"LogLevel\": {\n      \"Default\": \"\"\n    },\n    \n  }\n}";
        // A new key inside Logging, after LogLevel.
        let offset = text.find("    \n").unwrap() + 4;
        let place = place_at(text, offset).unwrap();
        assert_eq!(place.path, [Segment::Key("Logging".into())]);
        assert_eq!(place.slot, Slot::Key);
        assert_eq!(place.existing, ["LogLevel"]);
        // The value of Default, inside the quotes.
        let offset = text.find("\"\"").unwrap() + 1;
        let place = place_at(text, offset).unwrap();
        assert_eq!(
            place.path,
            [
                Segment::Key("Logging".into()),
                Segment::Key("LogLevel".into()),
                Segment::Key("Default".into())
            ]
        );
        assert_eq!(place.slot, Slot::Value);
        assert_eq!(&text[place.replace], "\"\"");
        // A key being typed: the quotes are replaced, and the key itself is not "existing".
        let text = "{ \"Allowed\": 1, \"Lo";
        let place = place_at(text, text.len()).unwrap();
        assert_eq!(place.slot, Slot::Key);
        assert_eq!(&text[place.replace], "\"Lo");
        assert_eq!(place.existing, ["Allowed"]);
        // In an array.
        let text = "{ \"a\": [1, ";
        let place = place_at(text, text.len()).unwrap();
        assert_eq!(place.path, [Segment::Key("a".into()), Segment::Index(1)]);
    }

    #[test]
    fn formats_keeping_comments() {
        let text = "{\"a\":1, // um\n\"b\":[ ],\"c\":{\"d\":[1,2]}, /* fim */ \"e\": {}}";
        let formatted = format(text, true, "  ").unwrap();
        assert_eq!(
            formatted,
            "{\n  \"a\": 1, // um\n  \"b\": [],\n  \"c\": {\n    \"d\": [\n      1,\n      2\n    ]\n  }, /* fim */ \"e\": {}\n}\n"
        );
        // Formatting twice gives the same.
        assert_eq!(format(&formatted, true, "  ").unwrap(), formatted);
        assert_eq!(format("{\"a\": }", false, "  "), None);
    }
}
