//! Snippet functions that read the code around the cursor.

use tree_sitter::Parser;

const TYPES: &[&str] =
    &["class_declaration", "struct_declaration", "record_declaration", "interface_declaration"];

/// Name of the innermost class, struct or record that contains `offset`, for `ClassName()`.
pub fn class_name(source: &str, offset: usize) -> Option<String> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_c_sharp::LANGUAGE.into()).ok()?;
    let tree = parser.parse(source, None)?;
    let mut node = tree.root_node().descendant_for_byte_range(offset, offset)?;
    loop {
        if TYPES.contains(&node.kind()) {
            let name = node.child_by_field_name("name")?;
            return name.utf8_text(source.as_bytes()).ok().map(str::to_owned);
        }
        node = node.parent()?;
    }
}

/// The `using` lines a snippet needs that the file does not have yet: where to insert them and
/// the text, after the file's last `using`, or at the top when it has none.
pub fn missing_usings(
    source: &str,
    imports: &[String],
    line_ending: &str,
) -> Option<(usize, String)> {
    let mut last_using_end = None;
    let mut present = Vec::new();
    let mut at = 0;
    for line in source.split_inclusive('\n') {
        let code = line.trim();
        if let Some(name) = code.strip_prefix("using ").and_then(|rest| rest.strip_suffix(';'))
            && !name.contains('=')
            && !name.starts_with("static ")
        {
            present.push(name.trim().to_owned());
            last_using_end = Some(at + line.len());
        } else if !(code.is_empty() || code.starts_with("//") || code.starts_with("global using")) {
            break;
        }
        at += line.len();
    }
    let missing: Vec<&String> = imports.iter().filter(|name| !present.contains(name)).collect();
    if missing.is_empty() {
        return None;
    }
    let lines: String = missing.iter().map(|name| format!("using {name};{line_ending}")).collect();
    Some(match last_using_end {
        // The last `using` may be the file's last line, without a line break.
        Some(end) if !source[..end].ends_with('\n') => {
            (end, format!("{line_ending}{}", lines.trim_end()))
        }
        Some(end) => (end, lines),
        None => (0, format!("{lines}{line_ending}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_innermost_class() {
        let source = "namespace Loja;\n\npublic class Pedido\n{\n    class Item\n    {\n        \n    }\n\n    \n}\n";
        let inside_item = source.find("        \n").unwrap() + 4;
        let inside_pedido = source.rfind("    \n}").unwrap() + 2;
        assert_eq!(class_name(source, inside_item).as_deref(), Some("Item"));
        assert_eq!(class_name(source, inside_pedido).as_deref(), Some("Pedido"));
        assert_eq!(class_name(source, 3), None);
    }

    #[test]
    fn records_and_structs_count() {
        let source = "record struct Ponto(int X)\n{\n    \n}\n";
        assert_eq!(class_name(source, source.find("    ").unwrap() + 2).as_deref(), Some("Ponto"));
    }

    #[test]
    fn adds_only_the_missing_usings() {
        let imports =
            vec!["System".to_owned(), "Microsoft.VisualStudio.TestTools.UnitTesting".to_owned()];
        let source = "using System;\nusing System.Linq;\n\nnamespace Loja;\n";
        assert_eq!(
            missing_usings(source, &imports, "\n"),
            Some((33, "using Microsoft.VisualStudio.TestTools.UnitTesting;\n".to_owned()))
        );
        assert_eq!(
            missing_usings("namespace Loja;\n", &imports[..1], "\n"),
            Some((0, "using System;\n\n".to_owned()))
        );
        assert_eq!(missing_usings(source, &imports[..1], "\n"), None);
    }
}
