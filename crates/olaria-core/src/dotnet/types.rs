//! Types declared in a C# file, read with tree-sitter.

use std::path::Path;

use tree_sitter::{Node, Parser};

const TYPE_KINDS: &[&str] = &[
    "class_declaration",
    "record_declaration",
    "struct_declaration",
    "interface_declaration",
    "enum_declaration",
    "delegate_declaration",
];

/// Names of the types declared at the top of the file, or right inside its namespaces.
pub fn top_level_types(source: &str) -> Vec<String> {
    let mut parser = Parser::new();
    if parser.set_language(&tree_sitter_c_sharp::LANGUAGE.into()).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else { return Vec::new() };
    let mut names = Vec::new();
    collect(tree.root_node(), source, &mut names);
    names
}

fn collect(node: Node, source: &str, names: &mut Vec<String>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "namespace_declaration" | "file_scoped_namespace_declaration" | "declaration_list" => {
                collect(child, source, names);
            }
            kind if TYPE_KINDS.contains(&kind) => {
                if let Some(name) = child.child_by_field_name("name") {
                    names.push(source[name.byte_range()].to_owned());
                }
            }
            _ => {}
        }
    }
}

/// Whether the file declares a type with its own name (`Pedido.cs` and `class Pedido`), the case
/// where renaming the file also offers to rename the type.
pub fn primary_type_matches(file: &Path, source: &str) -> bool {
    let Some(stem) = file.file_stem().map(|stem| stem.to_string_lossy()) else { return false };
    file.extension().is_some_and(|extension| extension == "cs")
        && top_level_types(source).iter().any(|name| *name == stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(file: &str, source: &str) -> bool {
        primary_type_matches(Path::new(file), source)
    }

    #[test]
    fn class_and_record_with_the_file_name_match() {
        assert!(matches("/a/Pedido.cs", "namespace Loja;\n\npublic class Pedido\n{\n}\n"));
        assert!(matches("/a/Item.cs", "namespace Loja { public record Item(int Id); }"));
        assert!(matches("/a/Lista.cs", "class Lista<T> { }"));
        assert!(!matches("/a/Pedido.txt", "class Pedido { }"));
    }

    #[test]
    fn other_names_and_nested_types_do_not_match() {
        assert!(!matches("/a/Pedido.cs", "class Cliente { class Pedido { } }"));
        assert!(!matches("/a/Program.cs", "Console.WriteLine(\"Olá\");\n"));
        assert!(!matches("/a/Vazio.cs", ""));
    }

    #[test]
    fn a_file_with_two_types_matches_the_one_with_its_name() {
        let source = "namespace Loja;\ninterface IPedido { }\nclass Pedido : IPedido { }\n";
        assert_eq!(top_level_types(source), ["IPedido", "Pedido"]);
        assert!(matches("/a/Pedido.cs", source));
    }
}
