//! One search engine for the quick find bar, the "Find" panel and replacing, so what the preview
//! shows is exactly what gets replaced.

use std::ops::Range;

use regex::{Captures, Regex, RegexBuilder};
use regex_syntax::ast::{ErrorKind, parse::Parser};

use crate::editing::search::{QueryError, SearchQuery};

/// A compiled [`SearchQuery`].
#[derive(Debug, Clone)]
pub struct Matcher {
    regex: Regex,
    whole_word: bool,
    is_regex: bool,
    preserve_case: bool,
}

impl Matcher {
    /// Fails with a message in Portuguese that says where the expression breaks.
    pub fn compile(query: &SearchQuery) -> Result<Self, QueryError> {
        if query.text.is_empty() {
            return Err(QueryError::Empty);
        }
        let text = match query.regex {
            true => {
                check_syntax(&query.text)?;
                query.text.clone()
            }
            false => regex::escape(&query.text),
        };
        // As in Visual Studio, `^` and `$` stand for each line, and `.` does not cross lines.
        let regex = RegexBuilder::new(&text)
            .case_insensitive(!query.match_case)
            .multi_line(true)
            .crlf(true)
            .build()
            .map_err(|error| QueryError::Pattern(short_error(&error.to_string())))?;
        Ok(Self {
            regex,
            whole_word: query.whole_word,
            is_regex: query.regex,
            preserve_case: query.preserve_case,
        })
    }

    /// Non-empty matches, in order and without overlap.
    pub fn find_all(&self, text: &str) -> Vec<Range<usize>> {
        self.captures(text).into_iter().map(|captures| whole(&captures)).collect()
    }

    /// The first match that starts at `at` or later.
    pub fn find_from(&self, text: &str, at: usize) -> Option<Range<usize>> {
        let mut at = at.min(text.len());
        while let Some(found) = self.regex.find_at(text, at) {
            let range = found.range();
            if !range.is_empty() && self.is_whole_word(text, &range) {
                return Some(range);
            }
            at = next_char(text, range.start)?;
        }
        None
    }

    /// Each match with the text that replaces it.
    pub fn replacements(&self, text: &str, replacement: &str) -> Vec<(Range<usize>, String)> {
        self.captures(text)
            .into_iter()
            .map(|captures| {
                let after = crate::editing::replace::expand(
                    replacement,
                    &captures,
                    self.is_regex,
                    self.preserve_case,
                );
                (whole(&captures), after)
            })
            .collect()
    }

    fn captures<'t>(&self, text: &'t str) -> Vec<Captures<'t>> {
        let mut found = Vec::new();
        let mut at = 0;
        while at <= text.len() {
            let Some(captures) = self.regex.captures_at(text, at) else { break };
            let range = whole(&captures);
            if range.is_empty() || !self.is_whole_word(text, &range) {
                // An empty match, like `^`, replaces nothing; a rejected one may hide a valid one
                // that starts inside it.
                match next_char(text, range.start) {
                    Some(next) => at = next,
                    None => break,
                }
                continue;
            }
            at = range.end;
            found.push(captures);
        }
        found
    }

    /// Words are made of letters, digits and `_`, as C# identifiers.
    fn is_whole_word(&self, text: &str, range: &Range<usize>) -> bool {
        if !self.whole_word {
            return true;
        }
        let before = text[..range.start].chars().next_back();
        let after = text[range.end..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    }
}

fn whole(captures: &Captures<'_>) -> Range<usize> {
    captures.get(0).map(|found| found.range()).unwrap_or_default()
}

fn next_char(text: &str, at: usize) -> Option<usize> {
    let char = text[at..].chars().next()?;
    Some(at + char.len_utf8())
}

pub(crate) fn is_word(char: char) -> bool {
    char.is_alphanumeric() || char == '_'
}

/// Parses first to say where the error is, which `regex` only shows in a drawing.
fn check_syntax(pattern: &str) -> Result<(), QueryError> {
    let Err(error) = Parser::new().parse(pattern) else { return Ok(()) };
    let reason = match error.kind() {
        ErrorKind::UnsupportedLookAround => {
            return Err(QueryError::Pattern(
                "Lookahead e lookbehind não são suportados.".to_owned(),
            ));
        }
        ErrorKind::GroupUnclosed => "parêntese sem fechar",
        ErrorKind::GroupUnopened => "parêntese fechado sem abrir",
        ErrorKind::ClassUnclosed => "colchete sem fechar",
        ErrorKind::RepetitionMissing => "repetição sem nada antes",
        ErrorKind::RepetitionCountUnclosed => "chave sem fechar",
        ErrorKind::EscapeUnexpectedEof => "barra invertida no fim",
        ErrorKind::EscapeUnrecognized => "escape desconhecido",
        ErrorKind::GroupNameDuplicate { .. } => "nome de grupo repetido",
        ErrorKind::GroupNameInvalid => "nome de grupo inválido",
        ErrorKind::ClassRangeInvalid => "intervalo invertido",
        _ => "sintaxe inválida",
    };
    let span = error.span();
    let at = span.start.offset;
    let near: String = pattern[at..].chars().next().map(String::from).unwrap_or_default();
    let place = match near.is_empty() {
        true => "no fim".to_owned(),
        false => format!("perto de `{near}` (coluna {})", pattern[..at].chars().count() + 1),
    };
    Err(QueryError::Pattern(format!("Expressão regular inválida {place}: {reason}.")))
}

/// The last line of `regex`'s message, without the drawing that points at the error.
fn short_error(message: &str) -> String {
    let last = message.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or(message);
    format!("Expressão regular inválida: {}", last.trim().trim_start_matches("error: "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(text: &str) -> SearchQuery {
        SearchQuery { text: text.into(), ..Default::default() }
    }

    fn found<'t>(query: &SearchQuery, text: &'t str) -> Vec<&'t str> {
        let matcher = Matcher::compile(query).unwrap();
        matcher.find_all(text).into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn literal_text_ignores_case_by_default() {
        assert_eq!(found(&query("pedido"), "Pedido pedido PEDIDO"), ["Pedido", "pedido", "PEDIDO"]);
        let exact = SearchQuery { match_case: true, ..query("pedido") };
        assert_eq!(found(&exact, "Pedido pedido"), ["pedido"]);
        assert_eq!(found(&query("a.b"), "a.b axb"), ["a.b"]);
    }

    #[test]
    fn whole_word_uses_identifier_boundaries() {
        let word = SearchQuery { whole_word: true, ..query("Pedido") };
        let text = "Pedido _Pedido Pedidos Pedido1 (Pedido) é_Pedido Pedido";
        assert_eq!(found(&word, text).len(), 3);
        // A rejected match does not hide a valid one that overlaps it.
        let word = SearchQuery { whole_word: true, ..query("aa") };
        let second = 4..6;
        assert_eq!(Matcher::compile(&word).unwrap().find_all("aaa aa"), [second]);
        // Starting with a symbol still works, which `\b` would not allow.
        let word = SearchQuery { whole_word: true, ..query("@x") };
        assert_eq!(found(&word, "a @x @xy"), ["@x"]);
    }

    #[test]
    fn regex_anchors_work_per_line_and_cross_lines_only_with_newline() {
        let regex = |text: &str| SearchQuery { regex: true, ..query(text) };
        assert_eq!(found(&regex(r"^\s*int"), "int a;\n  int b;\r\nx int"), ["int", "  int"]);
        assert_eq!(found(&regex(r"b;$"), "b;\r\nb;\n"), ["b;", "b;"]);
        assert_eq!(found(&regex(r"a.b"), "a\nb"), Vec::<&str>::new());
        assert_eq!(found(&regex(r"a\nb"), "a\nb"), ["a\nb"]);
        assert_eq!(found(&regex(r"x*"), "abc"), Vec::<&str>::new(), "matches vazios não contam");
    }

    #[test]
    fn find_from_wraps_nothing_and_skips_rejected_words() {
        let word = SearchQuery { whole_word: true, ..query("id") };
        let matcher = Matcher::compile(&word).unwrap();
        assert_eq!(matcher.find_from("id idade id", 1), Some(9..11));
        assert_eq!(matcher.find_from("id idade id", 10), None);
    }

    #[test]
    fn errors_say_where_and_why_in_portuguese() {
        let error = |text: &str| {
            let query = SearchQuery { regex: true, ..query(text) };
            Matcher::compile(&query).unwrap_err().to_string()
        };
        assert_eq!(
            error("(abc"),
            "Expressão regular inválida perto de `(` (coluna 1): parêntese sem fechar."
        );
        assert_eq!(
            error("a)"),
            "Expressão regular inválida perto de `)` (coluna 2): parêntese fechado sem abrir."
        );
        assert_eq!(error("(?=x)"), "Lookahead e lookbehind não são suportados.");
        assert!(error("*a").contains("repetição sem nada antes"));
        assert!(matches!(Matcher::compile(&query("")), Err(QueryError::Empty)));
    }

    #[test]
    fn dotnet_named_groups_are_accepted() {
        let query = SearchQuery { regex: true, ..query(r"(?<nome>\w+)=1") };
        assert_eq!(found(&query, "a=1"), ["a=1"]);
    }
}
