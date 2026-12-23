//! The snippets Olaria knows: the built-in ones and the user's, in
//! `~/.config/olaria/snippets/<linguagem>/`.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::{ParseError, Snippet, SnippetSource, builtin::CSHARP, parse};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    snippets: Vec<Snippet>,
}

/// The snippets that come with Olaria.
pub fn builtin() -> Catalog {
    let snippets = CSHARP
        .iter()
        .flat_map(|text| parse(text, SnippetSource::Builtin).unwrap_or_default())
        .collect();
    Catalog { snippets }
}

impl Catalog {
    pub fn all(&self) -> &[Snippet] {
        &self.snippets
    }

    /// Snippets of a language, by the editor's name for it (`csharp`), sorted by name.
    pub fn for_language(&self, language: &str) -> Vec<&Snippet> {
        let mut found: Vec<&Snippet> = self
            .snippets
            .iter()
            .filter(|snippet| snippet.language.eq_ignore_ascii_case(language))
            .collect();
        found.sort_by_key(|snippet| snippet.name().to_lowercase());
        found
    }

    /// The snippet typed by `shortcut`; the user's wins over a built-in one with the same name.
    pub fn by_shortcut(&self, language: &str, shortcut: &str) -> Option<&Snippet> {
        let mut found = self.snippets.iter().filter(|snippet| {
            snippet.language.eq_ignore_ascii_case(language)
                && snippet.kinds.expansion
                && snippet.shortcut.as_deref() == Some(shortcut)
        });
        let first = found.next()?;
        Some(
            found.find(|snippet| matches!(snippet.source, SnippetSource::User(_))).unwrap_or(first),
        )
    }

    /// The ones that go around a selection, for "Envolver com".
    pub fn surrounding(&self, language: &str) -> Vec<&Snippet> {
        let mut found = self.for_language(language);
        found.retain(|snippet| snippet.kinds.surrounds_with);
        found
    }

    /// Reads the user's folder: one folder per language with `.snippet` files. Files that do not
    /// read are returned with the reason.
    pub fn load_user(&mut self, folder: &Path) -> Vec<(PathBuf, ParseError)> {
        self.snippets.retain(|snippet| snippet.source == SnippetSource::Builtin);
        let mut failed = Vec::new();
        for file in snippet_files(folder) {
            let Ok(text) = fs::read_to_string(&file) else { continue };
            match parse(&text, SnippetSource::User(file.clone())) {
                Ok(snippets) => self.snippets.extend(snippets),
                Err(error) => failed.push((file, error)),
            }
        }
        failed
    }
}

/// `.snippet` files directly in the folder or one level down, sorted.
fn snippet_files(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = fs::read_dir(folder) else { return files };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Ok(inner) = fs::read_dir(&path) {
                files.extend(
                    inner.flatten().map(|entry| entry.path()).filter(|path| is_snippet(path)),
                );
            }
        } else if is_snippet(&path) {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn is_snippet(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("snippet"))
}

/// Copies a `.snippet` into the user's folder of its language, after checking it reads. A file
/// with the same name is kept: the copy gets ` (2)`, ` (3)`… like the Visual Studio import.
pub fn import(file: &Path, user_folder: &Path) -> Result<PathBuf, ImportError> {
    let text = fs::read_to_string(file)?;
    let snippets = parse(&text, SnippetSource::User(file.to_path_buf()))?;
    let language = snippets[0].language.to_lowercase();
    let folder = user_folder.join(language);
    fs::create_dir_all(&folder)?;
    let stem = file.file_stem().and_then(|stem| stem.to_str()).unwrap_or("trecho");
    let mut target = folder.join(format!("{stem}.snippet"));
    let mut number = 2;
    while target.exists() {
        target = folder.join(format!("{stem} ({number}).snippet"));
        number += 1;
    }
    fs::write(&target, text)?;
    Ok(target)
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Parse(#[from] ParseError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editing::snippets::{Context, expand};

    #[test]
    fn every_builtin_snippet_reads_and_expands() {
        let catalog = builtin();
        assert_eq!(catalog.all().len(), CSHARP.len());
        for snippet in catalog.all() {
            assert!(snippet.is_csharp(), "{}", snippet.title);
            let expansion = expand(snippet, &Context::default());
            assert!(!expansion.text.contains('$'), "{}: {}", snippet.title, expansion.text);
            assert!(expansion.end <= expansion.text.len());
        }
        let names: Vec<&str> = catalog.for_language("csharp").iter().map(|s| s.name()).collect();
        assert!(names.contains(&"prop") && names.contains(&"#region") && names.contains(&"ctor"));
        let surrounding: Vec<&str> =
            catalog.surrounding("csharp").iter().map(|s| s.name()).collect();
        assert!(surrounding.contains(&"try") && surrounding.contains(&"if"));
        assert!(!surrounding.contains(&"prop"));
    }

    #[test]
    fn prop_expands_like_visual_studio() {
        let catalog = builtin();
        let prop = catalog.by_shortcut("csharp", "prop").unwrap();
        assert_eq!(expand(prop, &Context::default()).text, "public int MyProperty { get; set; }");
        assert!(catalog.by_shortcut("csharp", "nada").is_none());
    }

    #[test]
    fn imported_snippets_join_and_win() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("prop.snippet");
        let text = include_str!("../../../assets/snippets/csharp/prop.snippet")
            .replace("{ get; set; }", "{ get; init; }");
        fs::write(&source, text).unwrap();
        let user = dir.path().join("snippets");
        let first = import(&source, &user).unwrap();
        let second = import(&source, &user).unwrap();
        assert_eq!(first, user.join("csharp/prop.snippet"));
        assert_eq!(second, user.join("csharp/prop (2).snippet"));

        let mut catalog = builtin();
        fs::write(user.join("csharp/ruim.snippet"), "<nada").unwrap();
        let failed = catalog.load_user(&user);
        assert_eq!(failed.len(), 1);
        let prop = catalog.by_shortcut("csharp", "prop").unwrap();
        assert!(matches!(prop.source, SnippetSource::User(_)));
        assert_eq!(expand(prop, &Context::default()).text, "public int MyProperty { get; init; }");
        assert!(import(&user.join("csharp/ruim.snippet"), &user).is_err());
    }
}
