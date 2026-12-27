//! CodeLens (OLARIA-047): the declarations that get a line of indicators above them, and what the
//! indicators say.
//!
//! The declarations come from the text, not from the server, so the line shows as soon as the file
//! opens and stays in place while the server thinks.

use std::{
    collections::{BTreeSet, HashMap},
    ops::Range,
    path::{Path, PathBuf},
};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tree_sitter::{Node, Parser};

use crate::dotnet::testing::{TestId, TestMethod};

/// Ferramentas › Opções do editor › CodeLens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensOptions {
    pub enabled: bool,
    pub references: bool,
    pub tests: bool,
    pub author: bool,
    pub changes: bool,
}

impl Default for LensOptions {
    fn default() -> Self {
        Self { enabled: true, references: true, tests: true, author: true, changes: true }
    }
}

/// One box of the options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LensKind {
    Enabled,
    References,
    Tests,
    Author,
    Changes,
}

impl LensOptions {
    pub fn kind_mut(&mut self, kind: LensKind) -> &mut bool {
        match kind {
            LensKind::Enabled => &mut self.enabled,
            LensKind::References => &mut self.references,
            LensKind::Tests => &mut self.tests,
            LensKind::Author => &mut self.author,
            LensKind::Changes => &mut self.changes,
        }
    }

    /// Whether the code gets the lines at all.
    pub fn shows(&self) -> bool {
        self.enabled && (self.references || self.tests || self.shows_git())
    }

    pub fn shows_git(&self) -> bool {
        self.author || self.changes
    }
}

/// A type or member of a file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Member {
    pub name: String,
    /// Where the name is, starting at 0, in UTF-16 units as the server counts.
    pub line: u32,
    pub column: u32,
    /// All the lines of the declaration.
    pub lines: Range<u32>,
}

/// The types, methods, properties and constructors of a C# text, in order, at most one per line.
pub fn members(source: &str) -> Vec<Member> {
    let mut parser = Parser::new();
    if parser.set_language(&tree_sitter_c_sharp::LANGUAGE.into()).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else { return Vec::new() };
    let mut found = Vec::new();
    collect(tree.root_node(), source, &mut found);
    found.sort_by_key(|member: &Member| (member.line, member.column));
    found.dedup_by_key(|member| member.line);
    found
}

fn collect(node: Node, source: &str, found: &mut Vec<Member>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        let is_member = matches!(
            child.kind(),
            "class_declaration"
                | "struct_declaration"
                | "interface_declaration"
                | "record_declaration"
                | "enum_declaration"
                | "method_declaration"
                | "property_declaration"
                | "constructor_declaration"
        );
        if is_member && let Some(name) = child.child_by_field_name("name") {
            let start = name.start_position();
            let before = &source[name.start_byte() - start.column..name.start_byte()];
            found.push(Member {
                name: source[name.byte_range()].to_owned(),
                line: start.row as u32,
                column: before.encode_utf16().count() as u32,
                lines: child.start_position().row as u32..child.end_position().row as u32 + 1,
            });
        }
        // Types inside other types, but nothing from inside a method.
        if matches!(
            child.kind(),
            "namespace_declaration"
                | "file_scoped_namespace_declaration"
                | "declaration_list"
                | "class_declaration"
                | "struct_declaration"
                | "interface_declaration"
                | "record_declaration"
                // A broken line does not take the rest of the file with it.
                | "ERROR"
        ) {
            collect(child, source, found);
        }
    }
}

/// The tests that use something at these places, with the line of each use. `read` gives the text
/// of a file.
pub fn tests_using(
    places: &[(PathBuf, u32)],
    tests: &[TestMethod],
    read: impl Fn(&Path) -> Option<String>,
) -> Vec<TestId> {
    let mut lines: HashMap<&Path, Vec<u32>> = HashMap::new();
    for (path, line) in places {
        lines.entry(path).or_default().push(*line);
    }
    let mut found = BTreeSet::new();
    for (path, lines) in lines {
        let here: Vec<&TestMethod> = tests.iter().filter(|test| test.file == path).collect();
        if here.is_empty() {
            continue;
        }
        let Some(text) = read(path) else { continue };
        for member in members(&text) {
            let Some(test) = here.iter().find(|test| test.line as u32 == member.line) else {
                continue;
            };
            if lines.iter().any(|line| member.lines.contains(line)) {
                found.insert(test.id.clone());
            }
        }
    }
    found.into_iter().collect()
}

/// "1 referência", "3 referências".
pub fn references_label(count: usize) -> String {
    match count {
        1 => "1 referência".to_owned(),
        _ => format!("{count} referências"),
    }
}

/// "1 alteração", "4 alterações".
pub fn changes_label(count: usize) -> String {
    match count {
        1 => "1 alteração".to_owned(),
        _ => format!("{count} alterações"),
    }
}

/// How long ago something happened, as in "há 3 dias".
pub fn ago(then: Timestamp, now: Timestamp) -> String {
    let minutes = now.duration_since(then).as_secs().max(0) / 60;
    let (hours, days) = (minutes / 60, minutes / (60 * 24));
    let count = |count: i64, one: &str, many: &str| match count {
        1 => format!("há 1 {one}"),
        _ => format!("há {count} {many}"),
    };
    match (minutes, hours, days) {
        (0, ..) => "agora".to_owned(),
        (_, 0, _) => count(minutes, "minuto", "minutos"),
        (_, _, 0) => count(hours, "hora", "horas"),
        (_, _, ..30) => count(days, "dia", "dias"),
        (_, _, ..365) => count(days / 30, "mês", "meses"),
        _ => count(days / 365, "ano", "anos"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "namespace Loja;\n\n/// <summary>Uma venda.</summary>\n[Serializable]\npublic class Venda\n{\n    private readonly int x;\n    public Venda() { }\n    [Obsolete]\n    public decimal Total()\n    {\n        int Local() => 1;\n        return Local();\n    }\n    /* é */ public int Preco => 1;\n    public enum Tipo { A, B }\n}\ninterface IA { void M(); }\n";

    #[test]
    fn types_and_members_get_a_line_but_fields_do_not() {
        let found = members(CODE);
        let told: Vec<_> =
            found.iter().map(|it| (it.name.as_str(), it.line, it.lines.clone())).collect();
        assert_eq!(
            told,
            [
                ("Venda", 4, 3..17),
                ("Venda", 7, 7..8),
                ("Total", 9, 8..14),
                ("Preco", 14, 14..15),
                ("Tipo", 15, 15..16),
                // `M` is on the same line, which has room for one.
                ("IA", 17, 17..18),
            ]
        );
        assert_eq!(found[3].column, 23);
    }

    #[test]
    fn broken_code_keeps_the_other_members() {
        let names: Vec<_> = members("class A\n{\n    void B() { x. }\n    void C() { }\n}\n")
            .into_iter()
            .map(|it| it.name)
            .collect();
        assert_eq!(names, ["A", "B", "C"]);
    }

    #[test]
    fn finds_the_tests_that_use_a_member() {
        let text = "class T\n{\n    [Fact]\n    void Soma()\n    {\n        Total();\n    }\n    [Fact]\n    void Outro() { }\n    void Ajuda() { Total(); }\n}\n";
        let test = |method: &str, line| TestMethod {
            id: TestId { project: "T.csproj".into(), class: "T".into(), method: method.into() },
            file: "T.cs".into(),
            line,
            traits: Vec::new(),
        };
        let tests = [test("Soma", 3), test("Outro", 8)];
        let places = [("T.cs".into(), 5), ("T.cs".into(), 9), ("Venda.cs".into(), 3)];
        let found = tests_using(&places, &tests, |_| Some(text.to_owned()));
        assert_eq!(found, [tests[0].id.clone()]);
    }

    #[test]
    fn labels_agree_with_the_count() {
        assert_eq!(references_label(0), "0 referências");
        assert_eq!(references_label(1), "1 referência");
        assert_eq!(changes_label(4), "4 alterações");
        let now: Timestamp = "2026-12-23T12:00:00Z".parse().unwrap();
        for (then, said) in [
            ("2026-12-23T11:59:40Z", "agora"),
            // A clock ahead of this one.
            ("2026-12-23T13:00:00Z", "agora"),
            ("2026-12-23T11:58:00Z", "há 2 minutos"),
            ("2026-12-23T11:00:00Z", "há 1 hora"),
            ("2026-12-20T11:00:00Z", "há 3 dias"),
            ("2026-11-20T12:00:00Z", "há 1 mês"),
            ("2024-10-20T12:00:00Z", "há 2 anos"),
        ] {
            assert_eq!(ago(then.parse().unwrap(), now), said, "{then}");
        }
    }

    #[test]
    fn turning_every_indicator_off_leaves_no_line() {
        let mut options = LensOptions::default();
        assert!(options.shows());
        for kind in [LensKind::References, LensKind::Tests, LensKind::Author, LensKind::Changes] {
            *options.kind_mut(kind) = false;
        }
        assert!(!options.shows());
    }
}
