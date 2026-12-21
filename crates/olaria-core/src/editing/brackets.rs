//! Pairs of `()`, `[]` and `{}` in the code, for coloring them by level and finding the match.
//!
//! Delimiters inside strings, characters and comments do not count, like in Visual Studio. The
//! scan is a small lexer per language instead of the syntax tree: it runs on every edit and must
//! stay cheap in files with thousands of lines.

use std::ops::Range;

/// The rules of a language that decide what is code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    /// Regular, verbatim (`@""`), interpolated (`$""`) and raw (`"""`) strings, `'c'` characters.
    CSharp,
    /// JavaScript and TypeScript: `'`, `"` and template strings with `${}`.
    Script,
    Json,
    Css,
    Sql,
    Yaml,
}

impl Syntax {
    /// The editor's language name, as given to the highlighter. `None` where pairs are not colored,
    /// like plain text, Markdown and markup.
    pub fn for_language(language: &str) -> Option<Self> {
        match language {
            "csharp" => Some(Self::CSharp),
            "javascript" | "typescript" => Some(Self::Script),
            "json" => Some(Self::Json),
            "css" => Some(Self::Css),
            "sql" => Some(Self::Sql),
            "yaml" => Some(Self::Yaml),
            _ => None,
        }
    }

    fn line_comment(self) -> &'static [u8] {
        match self {
            Self::CSharp | Self::Script | Self::Json => b"//",
            Self::Sql => b"--",
            Self::Yaml => b"#",
            Self::Css => b"",
        }
    }

    fn block_comment(self) -> bool {
        !matches!(self, Self::Yaml)
    }
}

/// An opening delimiter and the one that closes it, as byte offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    pub open: usize,
    pub close: usize,
    /// Nesting level, starting at 0. The colors repeat every three levels.
    pub depth: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brackets {
    /// In the order of the opening delimiters.
    pub pairs: Vec<Pair>,
    /// Delimiters without a partner, in order.
    pub orphans: Vec<usize>,
    /// Every delimiter that has a partner, sorted, with the index of its pair.
    index: Vec<(usize, usize)>,
}

impl Brackets {
    pub fn scan(text: &str, syntax: Syntax) -> Self {
        let mut scanner = Scanner {
            text: text.as_bytes(),
            syntax,
            at: 0,
            stack: Vec::new(),
            pairs: Vec::new(),
            orphans: Vec::new(),
        };
        scanner.code(None);
        for (open, _) in scanner.stack.drain(..) {
            scanner.orphans.push(open);
        }
        let mut pairs = scanner.pairs;
        pairs.sort_by_key(|pair| pair.open);
        let mut orphans = scanner.orphans;
        orphans.sort_unstable();
        let mut index: Vec<_> = pairs
            .iter()
            .enumerate()
            .flat_map(|(ix, pair)| [(pair.open, ix), (pair.close, ix)])
            .collect();
        index.sort_unstable();
        Self { pairs, orphans, index }
    }

    /// The pair of a delimiter right after the cursor or, failing that, right before it.
    pub fn at_cursor(&self, cursor: usize) -> Option<Pair> {
        let find = |offset: usize| {
            let found = self.index.binary_search_by_key(&offset, |(at, _)| *at).ok()?;
            Some(self.pairs[self.index[found].1])
        };
        find(cursor).or_else(|| cursor.checked_sub(1).and_then(find))
    }

    /// Where "Ir para o par" puts the cursor: on the other delimiter, like Visual Studio.
    pub fn partner(&self, cursor: usize) -> Option<usize> {
        let pair = self.at_cursor(cursor)?;
        let on_close = cursor == pair.close || cursor == pair.close + 1;
        Some(match on_close {
            true => pair.open,
            false => pair.close,
        })
    }

    /// Pairs with a delimiter inside `range`, for decorating only what is on screen.
    pub fn delimiters_in(&self, range: Range<usize>) -> impl Iterator<Item = (usize, usize)> + '_ {
        let start = self.index.partition_point(|(at, _)| *at < range.start);
        self.index[start..]
            .iter()
            .take_while(move |(at, _)| *at < range.end)
            .map(|(at, ix)| (*at, self.pairs[*ix].depth))
    }
}

struct Scanner<'a> {
    text: &'a [u8],
    syntax: Syntax,
    at: usize,
    /// Opening delimiters still waiting, with their byte.
    stack: Vec<(usize, u8)>,
    pairs: Vec<Pair>,
    orphans: Vec<usize>,
}

impl Scanner<'_> {
    fn syntax(&self) -> Syntax {
        self.syntax
    }

    fn peek(&self, ahead: usize) -> Option<u8> {
        self.text.get(self.at + ahead).copied()
    }

    fn starts_with(&self, prefix: &[u8]) -> bool {
        !prefix.is_empty() && self.text[self.at..].starts_with(prefix)
    }

    /// Code until the end, or until the `}` that ends an interpolation hole. `hole` is the stack
    /// size when the hole opened.
    fn code(&mut self, hole: Option<usize>) {
        while let Some(byte) = self.peek(0) {
            let syntax = self.syntax();
            if self.starts_with(syntax.line_comment()) && self.comment_can_start() {
                self.skip_line();
                continue;
            }
            if syntax.block_comment() && self.starts_with(b"/*") {
                self.skip_block_comment();
                continue;
            }
            match byte {
                b'(' | b'[' | b'{' => {
                    self.stack.push((self.at, byte));
                    self.at += 1;
                }
                b'}' if hole.is_some_and(|depth| self.stack.len() == depth) => return,
                b')' | b']' | b'}' => {
                    self.close(byte, hole.unwrap_or(0));
                    self.at += 1;
                }
                _ if self.string_start() => {}
                _ => self.at += 1,
            }
        }
    }

    fn comment_can_start(&self) -> bool {
        // In YAML, `#` only starts a comment after a space: `a#b` is text.
        self.syntax() != Syntax::Yaml
            || self.at == 0
            || matches!(self.text[self.at - 1], b' ' | b'\t' | b'\n' | b'\r')
    }

    fn close(&mut self, byte: u8, floor: usize) {
        let open = match byte {
            b')' => b'(',
            b']' => b'[',
            _ => b'{',
        };
        // A closing delimiter that matches an outer one also ends the ones left open inside.
        let found = self.stack[floor..].iter().rposition(|(_, b)| *b == open).map(|ix| ix + floor);
        match found {
            Some(ix) => {
                for (orphan, _) in self.stack.drain(ix + 1..) {
                    self.orphans.push(orphan);
                }
                if let Some((start, _)) = self.stack.pop() {
                    let depth = self.stack.len();
                    self.pairs.push(Pair { open: start, close: self.at, depth });
                }
            }
            None => self.orphans.push(self.at),
        }
    }

    fn skip_line(&mut self) {
        while let Some(byte) = self.peek(0) {
            if byte == b'\n' {
                return;
            }
            self.at += 1;
        }
    }

    fn skip_block_comment(&mut self) {
        self.at += 2;
        while self.peek(0).is_some() {
            if self.starts_with(b"*/") {
                self.at += 2;
                return;
            }
            self.at += 1;
        }
    }

    /// Skips a string or character starting here. `false` if none starts here.
    fn string_start(&mut self) -> bool {
        match self.syntax() {
            Syntax::CSharp => self.csharp_string(),
            Syntax::Script => match self.peek(0) {
                Some(b'`') => {
                    self.at += 1;
                    self.template();
                    true
                }
                Some(quote @ (b'"' | b'\'')) => self.quoted(quote, true),
                _ => false,
            },
            Syntax::Json => self.peek(0) == Some(b'"') && self.quoted(b'"', true),
            Syntax::Css => matches!(self.peek(0), Some(q @ (b'"' | b'\'')) if self.quoted(q, true)),
            Syntax::Sql => {
                matches!(self.peek(0), Some(q @ (b'"' | b'\'')) if self.quoted(q, false))
            }
            Syntax::Yaml => {
                let starts_value = self.at == 0
                    || matches!(
                        self.text[self.at - 1],
                        b' ' | b'\t' | b'\n' | b':' | b'[' | b'{' | b',' | b'-'
                    );
                match self.peek(0) {
                    Some(b'"') if starts_value => self.quoted(b'"', true),
                    Some(b'\'') if starts_value => self.quoted(b'\'', false),
                    _ => false,
                }
            }
        }
    }

    /// A string that ends at `quote` or at the end of the line.
    fn quoted(&mut self, quote: u8, backslash: bool) -> bool {
        self.at += 1;
        while let Some(byte) = self.peek(0) {
            match byte {
                b'\\' if backslash => self.at += 2,
                b'\n' => return true,
                _ if byte == quote => {
                    self.at += 1;
                    return true;
                }
                _ => self.at += 1,
            }
        }
        true
    }

    fn csharp_string(&mut self) -> bool {
        // Prefixes: `$`, `@`, `$@`, `@$`, several `$` for raw strings.
        let mut length = 0;
        let (mut interpolated, mut verbatim) = (false, false);
        while let Some(byte @ (b'$' | b'@')) = self.peek(length) {
            match byte {
                b'$' => interpolated = true,
                _ => verbatim = true,
            }
            length += 1;
        }
        match self.peek(length) {
            Some(b'"') => {}
            Some(b'\'') if length == 0 => return self.quoted(b'\'', true),
            _ => return false,
        }
        // Identifiers like `@class` were ruled out above: they are not followed by a quote.
        let quotes = self.text[self.at + length..].iter().take_while(|b| **b == b'"').count();
        self.at += length;
        if quotes >= 3 {
            // Raw string: ends at the same number of quotes. Its holes are not scanned.
            self.at += quotes;
            while self.peek(0).is_some() {
                let run = self.text[self.at..].iter().take_while(|b| **b == b'"').count();
                if run >= quotes {
                    self.at += run;
                    return true;
                }
                self.at += run.max(1);
            }
            return true;
        }
        self.at += 1;
        loop {
            let Some(byte) = self.peek(0) else { return true };
            match byte {
                b'"' if verbatim && self.peek(1) == Some(b'"') => self.at += 2,
                b'"' => {
                    self.at += 1;
                    return true;
                }
                b'\\' if !verbatim => self.at += 2,
                b'\n' if !verbatim => return true,
                b'{' if interpolated && self.peek(1) == Some(b'{') => self.at += 2,
                b'{' if interpolated => {
                    self.at += 1;
                    self.hole();
                }
                _ => self.at += 1,
            }
        }
    }

    /// JavaScript template string, after the backquote.
    fn template(&mut self) {
        while let Some(byte) = self.peek(0) {
            match byte {
                b'\\' => self.at += 2,
                b'`' => {
                    self.at += 1;
                    return;
                }
                b'$' if self.peek(1) == Some(b'{') => {
                    self.at += 2;
                    self.hole();
                }
                _ => self.at += 1,
            }
        }
    }

    /// Code inside `{}` of an interpolated string, after the `{`. The braces of the hole itself
    /// are part of the string and are not colored.
    fn hole(&mut self) {
        let depth = self.stack.len();
        self.code(Some(depth));
        if self.peek(0) == Some(b'}') {
            self.at += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(text: &str, brackets: &Brackets) -> Vec<String> {
        brackets
            .pairs
            .iter()
            .map(|pair| {
                format!(
                    "{}{}{}",
                    &text[pair.open..=pair.open],
                    &text[pair.close..=pair.close],
                    pair.depth
                )
            })
            .collect()
    }

    #[test]
    fn nesting_gives_each_level_its_depth() {
        let text = "void M() { var a = new[] { (1, 2) }; }";
        let brackets = Brackets::scan(text, Syntax::CSharp);
        assert_eq!(text_of(text, &brackets), ["()0", "{}0", "[]1", "{}1", "()2"]);
        assert!(brackets.orphans.is_empty());
    }

    #[test]
    fn strings_chars_and_comments_are_skipped() {
        let text = "f(\"(\", ')', @\"a\"\"(\", // (\n/* [ */ \"\"\"\n{\n\"\"\") {}";
        let brackets = Brackets::scan(text, Syntax::CSharp);
        assert_eq!(text_of(text, &brackets), ["()0", "{}0"]);
        assert!(brackets.orphans.is_empty());
    }

    #[test]
    fn interpolation_holes_are_code_but_their_braces_are_not_pairs() {
        let text = "$\"{{x}} {Call(a[0])} {(b ? \"(\" : c)}\"";
        let brackets = Brackets::scan(text, Syntax::CSharp);
        assert_eq!(text_of(text, &brackets), ["()0", "[]1", "()0"]);
        assert!(brackets.orphans.is_empty());
        let script = "`a ${f(x)} (`";
        assert_eq!(text_of(script, &Brackets::scan(script, Syntax::Script)), ["()0"]);
    }

    #[test]
    fn unmatched_delimiters_are_orphans() {
        let text = "a(b[c) ]{";
        let brackets = Brackets::scan(text, Syntax::CSharp);
        assert_eq!(text_of(text, &brackets), ["()0"]);
        // `[` was left open inside `()`, `]` closes nothing and `{` never closes.
        assert_eq!(brackets.orphans, [3, 7, 8]);
    }

    #[test]
    fn offsets_stay_right_with_crlf_and_accents() {
        let text = "// ação (\r\nif (x)\r\n{\r\n}\r\n";
        let brackets = Brackets::scan(text, Syntax::CSharp);
        let found: Vec<_> = brackets.pairs.iter().map(|pair| (pair.open, pair.close)).collect();
        let open = text.find("(x").unwrap();
        let brace = text.find('{').unwrap();
        assert_eq!(found, [(open, open + 2), (brace, text.find('}').unwrap())]);
    }

    #[test]
    fn the_cursor_finds_the_delimiter_after_or_before_it() {
        let text = "f(a)";
        let brackets = Brackets::scan(text, Syntax::CSharp);
        let pair = Pair { open: 1, close: 3, depth: 0 };
        assert_eq!(brackets.at_cursor(1), Some(pair));
        assert_eq!(brackets.at_cursor(2), Some(pair));
        assert_eq!(brackets.at_cursor(4), Some(pair));
        assert_eq!(brackets.at_cursor(0), None);
        assert_eq!(brackets.partner(1), Some(3));
        assert_eq!(brackets.partner(4), Some(1));
        assert_eq!(brackets.partner(3), Some(1));
    }

    #[test]
    fn other_languages_follow_their_own_rules() {
        let sql = "select f('(') -- (\nfrom t";
        assert_eq!(text_of(sql, &Brackets::scan(sql, Syntax::Sql)), ["()0"]);
        let yaml = "a: \"[\" # {\nb: it's [1]";
        assert_eq!(text_of(yaml, &Brackets::scan(yaml, Syntax::Yaml)), ["[]0"]);
        let css = "a[href='('] { /* } */ }";
        assert_eq!(text_of(css, &Brackets::scan(css, Syntax::Css)), ["[]0", "{}0"]);
        assert_eq!(Syntax::for_language("markdown"), None);
    }

    #[test]
    fn delimiters_in_a_range_come_in_order() {
        let text = "(a)\n(b(c))";
        let brackets = Brackets::scan(text, Syntax::CSharp);
        let found: Vec<_> = brackets.delimiters_in(4..10).collect();
        assert_eq!(found, [(4, 0), (6, 1), (8, 1), (9, 0)]);
    }
}
