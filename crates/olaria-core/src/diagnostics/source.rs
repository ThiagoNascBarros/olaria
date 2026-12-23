//! Finds in the code the function of a report, which only has its name.

use std::path::{Path, PathBuf};

use tree_sitter::{Node, Parser};

/// The file and the line, 0-based, of a function such as `Loja.Forno.Lento(int)`.
pub fn find(name: &str, files: &[PathBuf]) -> Option<(PathBuf, u32)> {
    let mut names = name.split('(').next()?.split('.').filter(|it| !it.is_empty()).rev();
    let function = names.next()?;
    let class = names.next().unwrap_or_default();
    let mut other = None;
    for path in files {
        // Most files do not even mention it.
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        let is_main = function == "Main" && class == "Program";
        if !is_main && !text.contains(function) && !text.contains(class) {
            continue;
        }
        match find_in(&text, class, function) {
            Some((line, true)) => return Some((path.clone(), line)),
            Some((line, false)) => _ = other.get_or_insert((path.clone(), line)),
            None => {}
        }
    }
    other
}

/// The line, and whether it is in the right class.
fn find_in(text: &str, class: &str, function: &str) -> Option<(u32, bool)> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_c_sharp::LANGUAGE.into()).ok()?;
    let tree = parser.parse(text, None)?;
    let mut found = None;
    look(tree.root_node(), text, "", (class, function), &mut found);
    found
}

fn look(
    node: Node,
    text: &str,
    around: &str,
    wanted: (&str, &str),
    found: &mut Option<(u32, bool)>,
) {
    let name = |node: Node| {
        let name = node.child_by_field_name("name")?;
        name.utf8_text(text.as_bytes()).ok().map(str::to_owned)
    };
    let (class, function) = wanted;
    let own = name(node).unwrap_or_default();
    // Inside a method, a local function or a lambda has the method around it in its name.
    let mut inner = around;
    let is_it = match node.kind() {
        "class_declaration"
        | "struct_declaration"
        | "record_declaration"
        | "interface_declaration" => {
            inner = &own;
            false
        }
        "method_declaration" => {
            inner = &own;
            own == function || (own == class && function == "(lambda)")
        }
        "local_function_statement" => own == function,
        "constructor_declaration" => matches!(function, "" | "ctor" | "cctor") && own == class,
        "property_declaration" => {
            function.strip_prefix("get_").or(function.strip_prefix("set_")) == Some(own.as_str())
        }
        "global_statement" => class == "Program" && function == "Main",
        _ => false,
    };
    if is_it {
        let is_right = around == class || own == class || node.kind() == "global_statement";
        if found.is_none_or(|(_, was_right)| is_right && !was_right) {
            let line = u32::try_from(node.start_position().row).unwrap_or_default();
            *found = Some((line, is_right));
        }
    }
    let mut cursor = node.walk();
    let children: Vec<_> = node.named_children(&mut cursor).collect();
    let inner = inner.to_owned();
    for child in children {
        look(child, text, &inner, wanted, found);
    }
}

/// Every `.cs` of a folder, without what the build makes.
pub fn code_files(root: &Path) -> Vec<PathBuf> {
    let walk = ignore::WalkBuilder::new(root)
        .filter_entry(|entry| !["bin", "obj"].iter().any(|it| entry.file_name() == *it))
        .build();
    let files = walk.flatten().map(ignore::DirEntry::into_path);
    files.filter(|path| path.extension().is_some_and(|extension| extension == "cs")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_function_of_the_right_class() {
        let folder = tempfile::tempdir().unwrap();
        let write =
            |name: &str, text: &str| std::fs::write(folder.path().join(name), text).unwrap();
        write("Program.cs", "using System;\nvar f = new Forno();\nstatic void Ler() { }\n");
        write("Outro.cs", "class Outro\n{\n    void Lento(int a) { }\n}\n");
        write(
            "Forno.cs",
            "class Forno\n{\n    public Forno() { }\n    void Lento(int a)\n    {\n        \
             int Soma() => 1;\n    }\n    int Total => 1;\n}\n",
        );
        let files = code_files(folder.path());
        assert_eq!(files.len(), 3);
        for (name, file, line) in [
            ("Loja.Forno.Lento(int)", "Forno.cs", 3),
            ("Outro.Lento(int)", "Outro.cs", 2),
            ("Loja.Forno.Lento.Soma()", "Forno.cs", 5),
            ("Forno..ctor()", "Forno.cs", 2),
            ("Forno.get_Total()", "Forno.cs", 7),
            ("Program.Main(string[])", "Program.cs", 1),
            ("Program.Main.Ler()", "Program.cs", 2),
        ] {
            assert_eq!(find(name, &files), Some((folder.path().join(file), line)), "{name}");
        }
        assert_eq!(find("System.String.Concat(string)", &files), None);
    }
}
