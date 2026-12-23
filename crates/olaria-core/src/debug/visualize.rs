//! What the visualizers show: formatted text and collections as tables.

use super::eval::Variable;

/// Most items a table brings from the program.
pub const MAX_ROWS: usize = 1000;

/// How a string can be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextView {
    Plain,
    Json,
    Xml,
    Html,
}

impl TextView {
    pub const ALL: [Self; 4] = [Self::Plain, Self::Json, Self::Xml, Self::Html];

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Texto",
            Self::Json => "JSON",
            Self::Xml => "XML",
            Self::Html => "HTML",
        }
    }

    /// The view that suits the text best.
    pub fn guess(text: &str) -> Self {
        let start = text.trim_start();
        let is_json = start.starts_with(['{', '['])
            && serde_json::from_str::<serde_json::Value>(start).is_ok();
        let lower: String = start.chars().take(200).collect::<String>().to_lowercase();
        if is_json {
            Self::Json
        } else if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
            Self::Html
        } else if start.starts_with('<') && roxmltree::Document::parse(start).is_ok() {
            Self::Xml
        } else {
            Self::Plain
        }
    }

    /// The text as this view shows it, or why it cannot.
    pub fn format(self, text: &str) -> Result<String, String> {
        match self {
            Self::Plain | Self::Html => Ok(text.to_owned()),
            Self::Json => serde_json::from_str::<serde_json::Value>(text)
                .and_then(|value| serde_json::to_string_pretty(&value))
                .map_err(|error| format!("Não é um JSON válido: {error}")),
            Self::Xml => match roxmltree::Document::parse(text) {
                Ok(document) => {
                    let mut lines = String::new();
                    if let Some(end) = text.find("?>").filter(|_| text.starts_with("<?xml")) {
                        lines.push_str(&text[..end + 2]);
                        lines.push('\n');
                    }
                    for node in document.root().children() {
                        write_xml(node, text, 0, &mut lines);
                    }
                    Ok(lines)
                }
                Err(error) => Err(format!("Não é um XML válido: {error}")),
            },
        }
    }
}

/// Writes one element per line. An element with text of its own stays as it was, since spaces
/// there are part of the content.
fn write_xml(node: roxmltree::Node, source: &str, depth: usize, out: &mut String) {
    let original = &source[node.range()];
    if node.is_text() && original.trim().is_empty() {
        return;
    }
    out.push_str(&"  ".repeat(depth));
    let has_text = node.children().any(|it| it.is_text() && !source[it.range()].trim().is_empty());
    let first = node.first_child().map(|child| child.range().start);
    let Some(first) = first.filter(|_| node.is_element() && !has_text) else {
        out.push_str(original);
        out.push('\n');
        return;
    };
    out.push_str(&source[node.range().start..first]);
    out.push('\n');
    for child in node.children() {
        write_xml(child, source, depth + 1, out);
    }
    let last = node.last_child().map_or(first, |child| child.range().end);
    out.push_str(&"  ".repeat(depth));
    out.push_str(&source[last..node.range().end]);
    out.push('\n');
}

/// A collection, one item per row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// `items` come with their members, which are empty for simple values. The columns are the
    /// public members of the first item that has any.
    pub fn new(items: &[(Variable, Vec<Variable>)]) -> Self {
        // By convention the names with `_` and `<` are fields behind a property.
        let is_shown = |member: &&Variable| {
            !member.name.starts_with(['_', '<'])
                // Made by the compiler in every record.
                && member.name != "EqualityContract"
                && !member.name.contains('.')
                && (member.expression.is_some() || member.reference == 0)
        };
        let columns: Vec<String> = items
            .iter()
            .find(|(_, members)| !members.is_empty())
            .map(|(_, members)| {
                members.iter().filter(is_shown).map(|member| member.name.clone()).collect()
            })
            .unwrap_or_default();
        let shown = |variable: &Variable| variable.text().unwrap_or_else(|| variable.value.clone());
        if columns.is_empty() {
            let rows = items.iter().map(|(item, _)| vec![shown(item)]).collect();
            return Self { columns: vec!["Valor".to_owned()], rows };
        }
        let cell = |members: &[Variable], column: &String| {
            members.iter().find(|member| member.name == *column).map(shown).unwrap_or_default()
        };
        let rows = items
            .iter()
            .map(|(_, members)| columns.iter().map(|column| cell(members, column)).collect())
            .collect();
        Self { columns, rows }
    }

    /// Positions of the rows with `text` in some cell, ignoring case.
    pub fn filter(&self, text: &str) -> Vec<usize> {
        let wanted = text.to_lowercase();
        let has = |row: &[String]| row.iter().any(|cell| cell.to_lowercase().contains(&wanted));
        let rows = self.rows.iter().enumerate();
        rows.filter(|(_, row)| has(row)).map(|(index, _)| index).collect()
    }

    /// Comma-separated values, as in RFC 4180.
    pub fn to_csv(&self) -> String {
        let mut out = String::new();
        for row in std::iter::once(&self.columns).chain(&self.rows) {
            for (index, cell) in row.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                match cell.contains([',', '"', '\n', '\r']) {
                    true => out.push_str(&format!("\"{}\"", cell.replace('"', "\"\""))),
                    false => out.push_str(cell),
                }
            }
            out.push_str("\r\n");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_and_formats_json_and_xml() {
        let json = r#"{"b":1,"a":[1]}"#;
        assert_eq!(TextView::guess(json), TextView::Json);
        let pretty = "{\n  \"b\": 1,\n  \"a\": [\n    1\n  ]\n}";
        assert_eq!(TextView::Json.format(json).unwrap(), pretty);
        assert!(TextView::Json.format("{").unwrap_err().contains("JSON"));

        let xml = "<?xml version=\"1.0\"?><a x=\"1\"><b>oi <i>tu</i></b><c/></a>";
        assert_eq!(TextView::guess(xml), TextView::Xml);
        assert_eq!(
            TextView::Xml.format(xml).unwrap(),
            "<?xml version=\"1.0\"?>\n<a x=\"1\">\n  <b>oi <i>tu</i></b>\n  <c/>\n</a>\n"
        );
        assert_eq!(TextView::guess("<html><br></html>"), TextView::Html);
        assert_eq!(TextView::guess("{0} itens"), TextView::Plain);
    }

    fn member(name: &str, value: &str, kind: &str) -> Variable {
        let expression = Some(format!("x.{name}"));
        Variable {
            name: name.into(),
            value: value.into(),
            kind: kind.into(),
            reference: 0,
            expression,
        }
    }

    #[test]
    fn a_table_has_the_public_members_as_columns() {
        let item = |name: &str, price: &str| {
            let members = vec![
                member("_cache", "0", "int"),
                member("Nome", &format!("\"{name}\""), "string"),
                member("Preco", price, "decimal"),
            ];
            (member("[0]", "{Item}", "Item"), members)
        };
        let table = Table::new(&[item("Tijolo, 6 furos", "2.5"), item("Telha", "4")]);
        assert_eq!(table.columns, ["Nome", "Preco"]);
        assert_eq!(table.rows[1], ["Telha", "4"]);
        assert_eq!(table.filter("tijolo"), [0]);
        assert_eq!(table.to_csv(), "Nome,Preco\r\n\"Tijolo, 6 furos\",2.5\r\nTelha,4\r\n");
    }

    #[test]
    fn simple_items_have_one_column() {
        let table = Table::new(&[(member("[0]", "3", "int"), Vec::new())]);
        assert_eq!((table.columns, table.rows), (vec!["Valor".into()], vec![vec!["3".into()]]));
    }
}
