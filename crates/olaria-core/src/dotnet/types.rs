//! Types declared in a C# file, read with tree-sitter.

use std::{ffi::OsStr, path::Path};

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
    type_names(source).into_iter().map(|(name, _)| name).collect()
}

/// Where the name of the top-level type `name` is: line and column in UTF-16 units, both from
/// 0, as the language server counts them.
pub fn type_name_position(source: &str, name: &str) -> Option<(u32, u32)> {
    let (_, node) = type_names(source).into_iter().find(|(found, _)| found == name)?;
    let line_start = source[..node.0].rfind('\n').map_or(0, |index| index + 1);
    let column = source[line_start..node.0].encode_utf16().count();
    Some((u32::try_from(node.1).ok()?, u32::try_from(column).ok()?))
}

/// Each top-level type with the byte offset and line of its name.
fn type_names(source: &str) -> Vec<(String, (usize, usize))> {
    let mut parser = Parser::new();
    if parser.set_language(&tree_sitter_c_sharp::LANGUAGE.into()).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else { return Vec::new() };
    let mut names = Vec::new();
    collect(tree.root_node(), source, &mut names);
    names
}

fn collect(node: Node, source: &str, names: &mut Vec<(String, (usize, usize))>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "namespace_declaration" | "file_scoped_namespace_declaration" | "declaration_list" => {
                collect(child, source, names);
            }
            kind if TYPE_KINDS.contains(&kind) => {
                if let Some(name) = child.child_by_field_name("name") {
                    let place = (name.start_byte(), name.start_position().row);
                    names.push((source[name.byte_range()].to_owned(), place));
                }
            }
            _ => {}
        }
    }
}

/// Whether `name` can be a C# identifier: a letter or `_`, then letters, digits or `_`, and not a
/// keyword.
pub fn is_identifier(name: &str) -> bool {
    const KEYWORDS: &[&str] = &[
        "abstract",
        "as",
        "base",
        "bool",
        "break",
        "byte",
        "case",
        "catch",
        "char",
        "checked",
        "class",
        "const",
        "continue",
        "decimal",
        "default",
        "delegate",
        "do",
        "double",
        "else",
        "enum",
        "event",
        "explicit",
        "extern",
        "false",
        "finally",
        "fixed",
        "float",
        "for",
        "foreach",
        "goto",
        "if",
        "implicit",
        "in",
        "int",
        "interface",
        "internal",
        "is",
        "lock",
        "long",
        "namespace",
        "new",
        "null",
        "object",
        "operator",
        "out",
        "override",
        "params",
        "private",
        "protected",
        "public",
        "readonly",
        "ref",
        "return",
        "sbyte",
        "sealed",
        "short",
        "sizeof",
        "stackalloc",
        "static",
        "string",
        "struct",
        "switch",
        "this",
        "throw",
        "true",
        "try",
        "typeof",
        "uint",
        "ulong",
        "unchecked",
        "unsafe",
        "ushort",
        "using",
        "virtual",
        "void",
        "volatile",
        "while",
    ];
    let mut letters = name.chars();
    let starts = letters.next().is_some_and(|letter| letter.is_alphabetic() || letter == '_');
    starts
        && letters.all(|letter| letter.is_alphanumeric() || letter == '_')
        && !KEYWORDS.contains(&name)
}

/// Whether the file declares a type with its own name (`Pedido.cs` and `class Pedido`), the case
/// where renaming the file also offers to rename the type.
pub fn primary_type_matches(file: &Path, source: &str) -> bool {
    let Some(stem) = file.file_stem().map(OsStr::to_string_lossy) else { return false };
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
    fn type_name_position_counts_utf16_columns() {
        let source = "namespace Loja;\n\n/// <summary>Ação</summary>\npublic class Pedido\n{\n}\n";
        assert_eq!(type_name_position(source, "Pedido"), Some((3, 13)));
        assert_eq!(type_name_position("/*é*/class Ação { }", "Ação"), Some((0, 11)));
        assert_eq!(type_name_position(source, "Cliente"), None);
    }

    #[test]
    fn names_that_cannot_be_type_names_are_not_identifiers() {
        assert!(is_identifier("Pedido"));
        assert!(is_identifier("Ação"));
        assert!(is_identifier("_privado2"));
        assert!(!is_identifier("Meu Pedido"));
        assert!(!is_identifier("2025"));
        assert!(!is_identifier("class"));
        assert!(!is_identifier(""));
        assert!(!is_identifier("Pedido-v2"));
    }

    #[test]
    fn a_file_with_two_types_matches_the_one_with_its_name() {
        let source = "namespace Loja;\ninterface IPedido { }\nclass Pedido : IPedido { }\n";
        assert_eq!(top_level_types(source), ["IPedido", "Pedido"]);
        assert!(matches("/a/Pedido.cs", source));
    }
}
