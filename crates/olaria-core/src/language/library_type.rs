//! What to show the C# server for it to find a type of a library: a closed file of the project, with
//! one more line that names the type (OLARIA-048).

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use ignore::WalkBuilder;

/// The line that names the type, and where its own name is: `Loja.Venda<T>` is `typeof(Loja.Venda<>)`.
pub fn mention(type_name: &str) -> (String, usize) {
    let mut name = String::new();
    let mut depth = 0;
    let mut start = 0;
    for letter in type_name.chars() {
        match letter {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ => {}
        }
        if depth == 0 || matches!(letter, '<' | ',') {
            name.push(letter);
        }
        if letter == '.' && depth == 0 {
            start = name.len();
        }
    }
    const BEFORE: &str = "file class OlariaMention { object it = typeof(global::";
    (format!("{BEFORE}{name}); }}\n"), BEFORE.len() + start)
}

/// What the build generated is never open; without it, any file that is not.
pub fn closed_file(folder: &Path, open: &HashSet<PathBuf>) -> Option<PathBuf> {
    let generated = WalkBuilder::new(folder.join("obj")).standard_filters(false).build();
    let generated = generated.flatten().map(ignore::DirEntry::into_path).filter(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.ends_with(".AssemblyInfo.cs") || name.ends_with(".GlobalUsings.g.cs")
    });
    let written = WalkBuilder::new(folder).build();
    let written = written.flatten().map(ignore::DirEntry::into_path).filter(|path| {
        path.extension().is_some_and(|it| it == "cs")
            && !path
                .components()
                .any(|part| matches!(part.as_os_str().to_str(), Some("obj" | "bin")))
    });
    generated.chain(written).find(|path| !open.contains(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_in_use_is_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (folder.path().join("A.cs"), folder.path().join("obj/App.AssemblyInfo.cs"));
        std::fs::write(&a, "").unwrap();
        assert_eq!(closed_file(folder.path(), &HashSet::new()), Some(a.clone()));
        assert_eq!(closed_file(folder.path(), &HashSet::from([a])), None);
        std::fs::create_dir(folder.path().join("obj")).unwrap();
        std::fs::write(&b, "").unwrap();
        assert_eq!(closed_file(folder.path(), &HashSet::new()), Some(b));
    }

    #[test]
    fn names_a_type_without_its_type_arguments() {
        let named = |name: &str| {
            let (line, column) = mention(name);
            let start = line.find("global::").unwrap() + "global::".len();
            let end = line.find(')').unwrap();
            (line[start..end].to_owned(), line[column..end].to_owned())
        };
        assert_eq!(named("Loja.Venda"), ("Loja.Venda".into(), "Venda".into()));
        assert_eq!(named("Loja.Mapa<K, V>.Item"), ("Loja.Mapa<,>.Item".into(), "Item".into()));
    }
}
