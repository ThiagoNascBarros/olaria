//! What was typed in "Ir para Tudo": the filter prefix, the text and an optional line.

/// The kinds of result, in the order of the filter buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Filter {
    Files,
    Recent,
    Types,
    Members,
    Symbols,
    Line,
}

impl Filter {
    pub const ALL: [Self; 6] =
        [Self::Files, Self::Recent, Self::Types, Self::Members, Self::Symbols, Self::Line];

    /// The prefix that chooses it, as in Visual Studio.
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Files => "f:",
            Self::Recent => "r:",
            Self::Types => "t:",
            Self::Members => "m:",
            Self::Symbols => "#",
            Self::Line => ":",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Files => "Arquivos",
            Self::Recent => "Arquivos recentes",
            Self::Types => "Tipos",
            Self::Members => "Membros",
            Self::Symbols => "Símbolos",
            Self::Line => "Linha",
        }
    }

    /// Whether results of this filter come from the C# server.
    pub fn is_symbol(self) -> bool {
        matches!(self, Self::Types | Self::Members | Self::Symbols)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    /// `None` is "Tudo".
    pub filter: Option<Filter>,
    /// The text to look for, without the prefix and the line.
    pub text: String,
    /// Line starting at 1, from `name:12` or `:12`.
    pub line: Option<u32>,
    /// Column starting at 1, from `:12:5`.
    pub column: Option<u32>,
}

impl Query {
    /// Reads what was typed. `t:Pedido` filters types; `Program.cs:12` goes to the line; `:12`
    /// and `:12:5` are the line of the current file.
    pub fn parse(typed: &str) -> Self {
        let typed = typed.trim_start();
        // The longest prefixes first: ":" is also the start of nothing else.
        let filter =
            Filter::ALL.into_iter().filter(|filter| *filter != Filter::Line).find(|filter| {
                typed.len() >= filter.prefix().len() && starts_with(typed, filter.prefix())
            });
        if let Some(filter) = filter {
            let (text, line, column) = split_line(typed[filter.prefix().len()..].trim());
            return Self { filter: Some(filter), text: text.to_owned(), line, column };
        }
        if let Some(rest) = typed.strip_prefix(':') {
            let (line, column) = parse_line(rest.trim());
            return Self { filter: Some(Filter::Line), text: String::new(), line, column };
        }
        let (text, line, column) = split_line(typed.trim());
        Self { filter: None, text: text.to_owned(), line, column }
    }

    /// The text to show in the box for this filter, keeping what was typed after the prefix.
    pub fn with_filter(typed: &str, filter: Option<Filter>) -> String {
        let query = Self::parse(typed);
        let rest = match (query.line, query.column) {
            (Some(line), Some(column)) => format!("{}:{line}:{column}", query.text),
            (Some(line), None) => format!("{}:{line}", query.text),
            _ => query.text,
        };
        match filter {
            None => rest,
            Some(Filter::Line) => format!(":{}", rest.trim_start_matches(':')),
            Some(filter) => format!("{}{rest}", filter.prefix()),
        }
    }

    pub fn shows(&self, filter: Filter) -> bool {
        self.filter.is_none_or(|chosen| chosen == filter)
    }
}

fn starts_with(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

/// Splits `name:12` and `name:12:5`.
fn split_line(text: &str) -> (&str, Option<u32>, Option<u32>) {
    let Some((name, rest)) = text.split_once(':') else { return (text, None, None) };
    match parse_line(rest) {
        (Some(line), column) => (name, Some(line), column),
        (None, _) if rest.is_empty() => (name, None, None),
        (None, _) => (text, None, None),
    }
}

fn parse_line(text: &str) -> (Option<u32>, Option<u32>) {
    let (line, column) = text.split_once(':').unwrap_or((text, ""));
    let line = line.trim().parse::<u32>().ok().map(|line| line.max(1));
    let column = column.trim().parse::<u32>().ok().map(|column| column.max(1));
    (line, column.filter(|_| line.is_some()))
}

/// Reads "linha" or "linha:coluna" of "Ir para linha", checking it against the file's lines.
/// Both start at 1.
pub fn parse_go_to_line(text: &str, lines: u32) -> Result<(u32, u32), String> {
    let out_of_range = || format!("A linha deve estar entre 1 e {lines}.");
    let text = text.trim();
    let (line, column) = text.split_once(':').unwrap_or((text, ""));
    let line: u32 = line.trim().parse().map_err(|_| out_of_range())?;
    let column: u32 = match column.trim() {
        "" => 1,
        column => column.parse().map_err(|_| out_of_range())?,
    };
    if line == 0 || line > lines || column == 0 {
        return Err(out_of_range());
    }
    Ok((line, column))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(typed: &str) -> (Option<Filter>, &str, Option<u32>, Option<u32>) {
        let query = Query::parse(typed);
        let text: &'static str = Box::leak(query.text.into_boxed_str());
        (query.filter, text, query.line, query.column)
    }

    #[test]
    fn prefixes_choose_the_filter() {
        assert_eq!(parsed("t:pedserv"), (Some(Filter::Types), "pedserv", None, None));
        assert_eq!(parsed("m: Salvar"), (Some(Filter::Members), "Salvar", None, None));
        assert_eq!(parsed("f:Program.cs:12"), (Some(Filter::Files), "Program.cs", Some(12), None));
        assert_eq!(parsed("r:"), (Some(Filter::Recent), "", None, None));
        assert_eq!(parsed("#Total"), (Some(Filter::Symbols), "Total", None, None));
        assert_eq!(parsed("T:Pedido").0, Some(Filter::Types));
    }

    #[test]
    fn lines_and_columns() {
        assert_eq!(parsed(":42"), (Some(Filter::Line), "", Some(42), None));
        assert_eq!(parsed(":42:7"), (Some(Filter::Line), "", Some(42), Some(7)));
        assert_eq!(parsed(":"), (Some(Filter::Line), "", None, None));
        assert_eq!(parsed("Program.cs:3"), (None, "Program.cs", Some(3), None));
        assert_eq!(parsed("Program.cs:"), (None, "Program.cs", None, None));
        assert_eq!(parsed("a:b"), (None, "a:b", None, None));
        assert_eq!(parsed(":0"), (Some(Filter::Line), "", Some(1), None));
    }

    #[test]
    fn plain_text_is_everything() {
        assert_eq!(parsed("  PS "), (None, "PS", None, None));
        assert!(Query::parse("x").shows(Filter::Files));
        assert!(!Query::parse("t:x").shows(Filter::Files));
    }

    #[test]
    fn a_filter_button_rewrites_the_prefix() {
        assert_eq!(Query::with_filter("pedido", Some(Filter::Types)), "t:pedido");
        assert_eq!(Query::with_filter("t:pedido", Some(Filter::Members)), "m:pedido");
        assert_eq!(Query::with_filter("t:pedido", None), "pedido");
        assert_eq!(Query::with_filter("Program.cs:4", Some(Filter::Files)), "f:Program.cs:4");
        assert_eq!(Query::with_filter("", Some(Filter::Line)), ":");
    }

    #[test]
    fn go_to_line_checks_the_range() {
        assert_eq!(parse_go_to_line("12", 245), Ok((12, 1)));
        assert_eq!(parse_go_to_line(" 12:8 ", 245), Ok((12, 8)));
        assert_eq!(parse_go_to_line("245", 245), Ok((245, 1)));
        assert!(parse_go_to_line("246", 245).is_err());
        assert!(parse_go_to_line("0", 245).is_err());
        assert!(parse_go_to_line("abc", 245).is_err());
        assert!(parse_go_to_line("", 245).is_err());
    }
}
