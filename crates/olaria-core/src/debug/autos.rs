//! "Automáticos": what the current statement and the one before it use.

use tree_sitter::{Node, Parser};

/// Variables and members mentioned on `line` (0-based) and on the previous line with code, in the
/// order they appear. Method calls are left out, since evaluating them could change the program.
pub fn expressions(source: &str, line: usize) -> Vec<String> {
    let mut parser = Parser::new();
    if parser.set_language(&tree_sitter_c_sharp::LANGUAGE.into()).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else { return Vec::new() };
    let is_code = |text: &str| {
        let text = text.trim();
        !text.is_empty() && !text.starts_with("//") && text.chars().any(char::is_alphanumeric)
    };
    let lines: Vec<_> = source.split('\n').collect();
    let before = lines.iter().take(line).rposition(|text| is_code(text));
    let mut found = Vec::new();
    for row in before.into_iter().chain([line]) {
        visit(tree.root_node(), row, source, &mut found);
    }
    found
}

fn visit(node: Node, row: usize, source: &str, found: &mut Vec<String>) {
    if node.start_position().row > row || node.end_position().row < row {
        return;
    }
    let starts_here = node.start_position().row == row && node.end_position().row == row;
    if starts_here && is_readable(node) && is_used_as_value(node) {
        let text = &source[node.byte_range()];
        if !found.iter().any(|known| known == text) {
            found.push(text.to_owned());
        }
        // In `pedido.Total`, `pedido` is also of interest.
        if let Some(owner) = node.child_by_field_name("expression") {
            visit(owner, row, source, found);
        }
        return;
    }
    let mut cursor = node.walk();
    let children: Vec<_> = node.children(&mut cursor).collect();
    for child in children {
        visit(child, row, source, found);
    }
}

/// Names, `a.b` and `a[0]`, with nothing inside that runs code of the program.
fn is_readable(node: Node) -> bool {
    match node.kind() {
        "identifier" | "this" | "integer_literal" | "string_literal" => true,
        "member_access_expression" => {
            node.child_by_field_name("expression").is_some_and(is_readable)
                && node.child_by_field_name("name").is_some_and(|name| name.kind() == "identifier")
        }
        "element_access_expression" => {
            let mut cursor = node.walk();
            node.named_children(&mut cursor).all(|child| match child.kind() {
                "bracketed_argument_list" | "argument" => {
                    let mut cursor = child.walk();
                    child.named_children(&mut cursor).all(|inner| {
                        is_readable(inner)
                            || (inner.kind() == "argument"
                                && inner.named_child(0).is_some_and(is_readable))
                    })
                }
                _ => is_readable(child),
            })
        }
        _ => false,
    }
}

/// Whether the node is a value, and not a type, a method being called or a declared name of
/// something that is not a variable.
fn is_used_as_value(node: Node) -> bool {
    if matches!(node.kind(), "integer_literal" | "string_literal" | "this") {
        return false;
    }
    let Some(parent) = node.parent() else { return false };
    let is_field = |name: &str| parent.child_by_field_name(name) == Some(node);
    match parent.kind() {
        "invocation_expression" => !is_field("function"),
        "variable_declarator" | "parameter" => is_field("name") || !is_field("type"),
        "argument" => !is_field("name"),
        "foreach_statement" => is_field("left") || is_field("right"),
        "member_access_expression" => is_field("expression"),
        "variable_declaration" | "object_creation_expression" | "cast_expression" => {
            !is_field("type")
        }
        "assignment_expression" => {
            // `Name = value` of an object initializer is a member of the new object.
            !(is_field("left")
                && parent.parent().is_some_and(|it| it.kind() == "initializer_expression"))
        }
        kind => {
            !kind.ends_with("_declaration")
                && !matches!(
                    kind,
                    "qualified_name"
                        | "generic_name"
                        | "type_argument_list"
                        | "using_directive"
                        | "attribute"
                        | "array_type"
                        | "nullable_type"
                        | "name_colon"
                        | "local_function_statement"
                        | "typeof_expression"
                        | "implicit_parameter"
                        | "as_expression"
                        | "declaration_pattern"
                )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"var pedido = new Pedido(7) { Cliente = "Zé" };
var total = pedido.Total * taxa;

// um comentário
total = Somar(total, itens[0].Preco);
foreach (var item in pedido.Itens)
{
    Console.WriteLine($"{item.Nome}");
}
int Dobro(int x) => x * 2;
List<Item> lista = Buscar<Item>(chave: total);
"#;

    #[test]
    fn takes_the_line_and_the_one_before() {
        assert_eq!(
            expressions(SOURCE, 4),
            ["total", "pedido.Total", "pedido", "taxa", "itens[0].Preco", "itens[0]", "itens"]
        );
    }

    #[test]
    fn leaves_out_calls_types_and_initializers() {
        assert_eq!(expressions(SOURCE, 0), ["pedido"]);
        assert_eq!(expressions(SOURCE, 10), ["x", "lista", "total"]);
    }

    #[test]
    fn sees_inside_interpolated_text_and_loops() {
        let found = expressions(SOURCE, 7);
        assert!(found.contains(&"item.Nome".to_owned()), "{found:?}");
        assert!(expressions(SOURCE, 5).contains(&"pedido.Itens".to_owned()));
        assert!(expressions(SOURCE, 5).contains(&"item".to_owned()));
    }

    #[test]
    fn a_line_past_the_end_has_nothing() {
        assert!(expressions("", 40).is_empty());
    }
}
