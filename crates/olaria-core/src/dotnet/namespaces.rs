//! Namespace of a new C# file: the project's root namespace plus one part per folder.

use std::{fs, path::Path};

/// Words that C# reserves and that cannot name a type.
const RESERVED: [&str; 77] = [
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

pub fn is_reserved_word(name: &str) -> bool {
    RESERVED.contains(&name)
}

/// Turns any text into a valid C# identifier: what is not a letter, a digit or `_` becomes `_`,
/// and a leading digit gets `_` in front (`2025-dados` becomes `_2025_dados`).
pub fn to_identifier(text: &str) -> String {
    let mut identifier: String = text
        .chars()
        .map(|letter| match letter.is_alphanumeric() || letter == '_' {
            true => letter,
            false => '_',
        })
        .collect();
    if identifier.is_empty() || identifier.starts_with(|letter: char| letter.is_numeric()) {
        identifier.insert(0, '_');
    }
    identifier
}

/// One namespace from a dotted name: each part becomes an identifier, and keywords get `@`.
fn dotted(name: &str) -> Vec<String> {
    name.split('.')
        .map(|part| match to_identifier(part) {
            part if is_reserved_word(&part) => format!("@{part}"),
            part => part,
        })
        .collect()
}

/// `<RootNamespace>` of the `.csproj`, or else the project file's name.
pub fn root_namespace(csproj: &Path) -> String {
    let declared = fs::read_to_string(csproj).ok().and_then(|text| {
        let document = roxmltree::Document::parse(text.trim_start_matches('\u{feff}')).ok()?;
        let node = document.descendants().find(|node| node.has_tag_name("RootNamespace"))?;
        node.text().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
    });
    let name = declared.unwrap_or_else(|| {
        csproj.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
    });
    dotted(&name).join(".")
}

/// Namespace of a file created in `folder`. A folder outside the project uses only the root.
pub fn namespace_for(csproj: &Path, folder: &Path) -> String {
    let mut parts = vec![root_namespace(csproj)];
    let project_dir = csproj.parent().unwrap_or(Path::new(""));
    if let Ok(relative) = folder.strip_prefix(project_dir) {
        for component in relative.components() {
            parts.extend(dotted(&component.as_os_str().to_string_lossy()));
        }
    }
    parts.join(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
        let file = dir.join(name);
        fs::write(&file, format!("<Project Sdk=\"Microsoft.NET.Sdk\">{body}</Project>")).unwrap();
        file
    }

    #[test]
    fn folders_become_parts_of_the_namespace() {
        let dir = tempfile::tempdir().unwrap();
        let csproj = project(dir.path(), "Loja.csproj", "");
        assert_eq!(namespace_for(&csproj, &dir.path().join("Modelos")), "Loja.Modelos");
        assert_eq!(namespace_for(&csproj, dir.path()), "Loja");
    }

    #[test]
    fn root_namespace_comes_from_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let body = "<PropertyGroup><RootNamespace>Empresa.Loja</RootNamespace></PropertyGroup>";
        let csproj = project(dir.path(), "Loja.csproj", body);
        assert_eq!(namespace_for(&csproj, &dir.path().join("Modelos")), "Empresa.Loja.Modelos");
    }

    #[test]
    fn invalid_characters_become_underscores() {
        let dir = tempfile::tempdir().unwrap();
        let csproj = project(dir.path(), "Minha Loja.csproj", "");
        assert_eq!(
            namespace_for(&csproj, &dir.path().join("2025-dados")),
            "Minha_Loja._2025_dados"
        );
        assert_eq!(
            namespace_for(&csproj, &dir.path().join("Pasta com espaço")),
            "Minha_Loja.Pasta_com_espaço"
        );
        assert_eq!(namespace_for(&csproj, &dir.path().join("class")), "Minha_Loja.@class");
    }

    #[test]
    fn folder_outside_the_project_uses_only_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let csproj = project(&dir.path().join("."), "Loja.Cli.csproj", "");
        assert_eq!(namespace_for(&csproj, Path::new("/outro/lugar")), "Loja.Cli");
    }

    #[test]
    fn identifiers_and_reserved_words() {
        assert_eq!(to_identifier("Pedido"), "Pedido");
        assert_eq!(to_identifier("meu-pedido novo"), "meu_pedido_novo");
        assert_eq!(to_identifier("1a"), "_1a");
        assert!(is_reserved_word("class") && is_reserved_word("int"));
        assert!(!is_reserved_word("Pedido"));
    }
}
