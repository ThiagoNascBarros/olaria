//! Where the program can stop and where it can go in: the lines with code, for "Executar até o
//! Cursor", and the calls of a line, for "Entrar em Específico".

use std::collections::BTreeSet;

use tree_sitter::{Node, Parser, Tree};

/// A call the user can choose to go into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub name: String,
    /// Where the name is, in bytes.
    pub offset: usize,
}

fn parse(source: &str) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_c_sharp::LANGUAGE.into()).ok()?;
    parser.parse(source, None)
}

/// Lines, 0-based, where the program can stop.
pub fn executable_lines(source: &str) -> BTreeSet<usize> {
    let mut lines = BTreeSet::new();
    if let Some(tree) = parse(source) {
        find_lines(tree.root_node(), source, &mut lines);
    }
    lines
}

fn find_lines(node: Node, source: &str, lines: &mut BTreeSet<usize>) {
    let (start, end) = (node.start_position().row, node.end_position().row);
    let has_value = || source.get(node.byte_range()).is_some_and(|text| text.contains('='));
    match node.kind() {
        "block" if node.parent().is_some_and(is_function) => lines.extend([start, end]),
        "local_declaration_statement" if has_value() => {
            lines.extend((!source[node.byte_range()].starts_with("const ")).then_some(start));
        }
        "expression_statement"
        | "return_statement"
        | "if_statement"
        | "for_statement"
        | "foreach_statement"
        | "while_statement"
        | "do_statement"
        | "switch_statement"
        | "throw_statement"
        | "yield_statement"
        | "break_statement"
        | "continue_statement"
        | "using_statement"
        | "lock_statement"
        | "fixed_statement"
        | "goto_statement" => {
            lines.insert(start);
        }
        "arrow_expression_clause" => {
            lines.extend(node.named_child(0).map(|value| value.start_position().row));
        }
        // Code of the constructor, written next to the field.
        "field_declaration" if has_value() => {
            lines.extend((!source[node.byte_range()].contains("const ")).then_some(start));
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        find_lines(child, source, lines);
    }
}

fn is_function(node: Node) -> bool {
    matches!(
        node.kind(),
        "method_declaration"
            | "constructor_declaration"
            | "destructor_declaration"
            | "operator_declaration"
            | "conversion_operator_declaration"
            | "local_function_statement"
            | "accessor_declaration"
            | "lambda_expression"
            | "anonymous_method_expression"
    )
}

/// The calls of the statement that starts on `line`, 0-based, in the order they happen: the ones
/// in the arguments come before the one that takes them.
pub fn calls(source: &str, line: usize) -> Vec<Call> {
    let mut found = Vec::new();
    if let Some(tree) = parse(source) {
        find_statement(tree.root_node(), line, source, &mut found);
    }
    found
}

fn find_statement(node: Node, line: usize, source: &str, found: &mut Vec<Call>) {
    if node.start_position().row > line || node.end_position().row < line {
        return;
    }
    let starts_here = node.start_position().row == line;
    let is_statement = node.kind().ends_with("_statement") && node.kind() != "global_statement";
    if starts_here && (is_statement || node.kind() == "arrow_expression_clause") {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            find_calls(child, source, found);
        }
    } else {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            find_statement(child, line, source, found);
        }
    }
}

fn find_calls(node: Node, source: &str, found: &mut Vec<Call>) {
    let kind = node.kind();
    // What is inside these runs at another moment.
    if kind == "block" || kind.ends_with("_statement") || is_function(node) {
        return;
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        find_calls(child, source, found);
    }
    let (called, prefix) = match kind {
        "invocation_expression" => (node.child_by_field_name("function"), ""),
        "object_creation_expression" => (node.child_by_field_name("type"), "new "),
        _ => return,
    };
    let Some(name) = called.and_then(last_name) else { return };
    let text = &source[name.byte_range()];
    if text != "nameof" {
        found.push(Call { name: format!("{prefix}{text}"), offset: name.start_byte() });
    }
}

/// The name in `a.b.Name<int>`, `a?.Name` and `Name`.
fn last_name(node: Node) -> Option<Node> {
    match node.kind() {
        "identifier" => Some(node),
        "generic_name" => node.named_child(0).and_then(last_name),
        _ => node
            .child_by_field_name("name")
            .or_else(|| {
                node.named_child(u32::try_from(node.named_child_count()).ok()?.checked_sub(1)?)
            })
            .and_then(last_name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"using System;
// Um comentário.
var x = Ler();
int vazio;
Salvar(Calcular(x), loja?.Formatar<int>(y));

class Pedido
{
    private readonly int _n = 1;
    const int Maximo = 3;
    public int Total => Itens.Sum(i => i.Preco());

    public void Fechar()
    {
        if (Pode(new Item("a")))
        {
            Lista.Add(nameof(Pedido)).Ordenar();
        }
        foreach (var item in Itens) Somar(item);
    }
}
"#;

    #[test]
    fn knows_where_the_program_can_stop() {
        let lines: Vec<_> = executable_lines(SOURCE).into_iter().collect();
        assert_eq!(lines, [2, 4, 8, 10, 13, 14, 16, 18, 19]);
    }

    #[test]
    fn lists_the_calls_in_the_order_they_happen() {
        let names = |line: usize| -> Vec<String> {
            calls(SOURCE, line).into_iter().map(|call| call.name).collect()
        };
        assert_eq!(names(4), ["Calcular", "Formatar", "Salvar"]);
        assert_eq!(names(2), ["Ler"]);
        assert_eq!(names(14), ["new Item", "Pode"]);
        assert_eq!(names(16), ["Add", "Ordenar"]);
        assert_eq!(names(10), ["Sum"]);
        assert!(names(1).is_empty() && names(13).is_empty());
        let call = &calls(SOURCE, 4)[1];
        assert!(SOURCE[call.offset..].starts_with("Formatar<int>"));
    }
}
