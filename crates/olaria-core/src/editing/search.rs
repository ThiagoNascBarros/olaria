//! Lista e busca nos arquivos de uma solução, respeitando o `.gitignore`.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use ignore::{WalkBuilder, WalkState, overrides::OverrideBuilder};
use regex::{Regex, RegexBuilder};

use crate::{
    dotnet::solution::Solution,
    editing::document::{MAX_BYTES, decode_text},
};

const MAX_MATCHES: usize = 2_000;
const MAX_FILES: usize = 100_000;
/// Uma linha de arquivo gerado pode ter megabytes; o painel só mostra o começo.
const MAX_LINE: usize = 400;

#[derive(Debug, thiserror::Error)]
pub enum QueryError {
    #[error("Expressão regular inválida: {0}")]
    Pattern(String),
    #[error("Filtro de arquivos inválido: {0}")]
    Include(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
    /// Padrões separados por vírgula ou espaço, como `*.cs, *.json`.
    pub include: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatches {
    pub path: PathBuf,
    pub lines: Vec<LineMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMatch {
    /// A partir de 0.
    pub line: u32,
    /// Em caracteres, a partir de 0.
    pub column: u32,
    /// A linha sem o recuo, cortada se for longa demais.
    pub text: String,
    /// Trecho de `text` a destacar, em bytes.
    pub highlight: std::ops::Range<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub files: Vec<FileMatches>,
    pub matches: usize,
    /// A busca parou ao chegar no limite de resultados.
    pub truncated: bool,
}

/// Pastas onde procurar: a raiz e os projetos que ficam fora dela.
pub fn roots(solution: &Solution) -> Vec<PathBuf> {
    let mut roots = vec![solution.root.clone()];
    for project in solution.projects() {
        if project.exists && !roots.iter().any(|root| project.dir().starts_with(root)) {
            roots.push(project.dir().to_path_buf());
        }
    }
    roots
}

fn walker(roots: &[PathBuf]) -> Option<WalkBuilder> {
    let (first, rest) = roots.split_first()?;
    let mut builder = WalkBuilder::new(first);
    for root in rest {
        builder.add(root);
    }
    // Sem `require_git`, o `.gitignore` vale mesmo antes do `git init`.
    builder.require_git(false).filter_entry(|entry| {
        let is_output = matches!(entry.file_name().to_str(), Some("bin" | "obj" | "node_modules"));
        !(is_output && entry.depth() > 0 && entry.path().is_dir())
    });
    Some(builder)
}

/// Todos os arquivos, para "Ir para arquivo".
pub fn list_files(roots: &[PathBuf]) -> Vec<PathBuf> {
    let Some(walker) = walker(roots) else { return Vec::new() };
    walker
        .build()
        .flatten()
        .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
        .map(ignore::DirEntry::into_path)
        .take(MAX_FILES)
        .collect()
}

fn pattern(query: &SearchQuery) -> Result<Regex, QueryError> {
    let text = if query.regex { query.text.clone() } else { regex::escape(&query.text) };
    let text = if query.whole_word { format!(r"\b(?:{text})\b") } else { text };
    RegexBuilder::new(&text)
        .case_insensitive(!query.match_case)
        .build()
        .map_err(|error| QueryError::Pattern(error.to_string()))
}

/// Procura em todos os arquivos de texto.
///
/// `unsaved` traz o texto em edição dos arquivos abertos, que vale mais que o do disco. Levantar
/// `cancel` interrompe a busca e devolve o que já foi achado.
pub fn search(
    roots: &[PathBuf],
    query: &SearchQuery,
    unsaved: &HashMap<PathBuf, String>,
    cancel: &AtomicBool,
) -> Result<SearchResults, QueryError> {
    if query.text.is_empty() {
        return Ok(SearchResults::default());
    }
    let pattern = pattern(query)?;
    let Some(mut walker) = walker(roots) else { return Ok(SearchResults::default()) };

    let mut overrides = OverrideBuilder::new(&roots[0]);
    for glob in query.include.split([',', ' ', ';']).filter(|glob| !glob.is_empty()) {
        overrides.add(glob).map_err(|error| QueryError::Include(error.to_string()))?;
    }
    walker.overrides(overrides.build().map_err(|error| QueryError::Include(error.to_string()))?);

    let (found, count) = (Mutex::new(Vec::new()), AtomicUsize::new(0));
    walker.build_parallel().run(|| {
        Box::new(|entry| {
            if cancel.load(Ordering::Relaxed) || count.load(Ordering::Relaxed) >= MAX_MATCHES {
                return WalkState::Quit;
            }
            let Ok(entry) = entry else { return WalkState::Continue };
            if entry.file_type().is_some_and(|kind| kind.is_file()) {
                let text = match unsaved.get(entry.path()) {
                    Some(text) => Some(text.clone()),
                    None => read_text(entry.path()),
                };
                let lines = text.map(|text| search_text(&text, &pattern)).unwrap_or_default();
                if !lines.is_empty() {
                    count.fetch_add(lines.len(), Ordering::Relaxed);
                    let file = FileMatches { path: entry.into_path(), lines };
                    found.lock().unwrap_or_else(PoisonError::into_inner).push(file);
                }
            }
            WalkState::Continue
        })
    });

    let mut files = found.into_inner().unwrap_or_else(PoisonError::into_inner);
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let matches = files.iter().map(|file| file.lines.len()).sum();
    Ok(SearchResults { files, matches, truncated: matches >= MAX_MATCHES })
}

fn read_text(path: &Path) -> Option<String> {
    let size = fs::metadata(path).ok()?.len();
    (size <= MAX_BYTES).then(|| decode_text(&fs::read(path).ok()?))?
}

fn search_text(text: &str, pattern: &Regex) -> Vec<LineMatch> {
    let mut matches = Vec::new();
    for (number, line) in text.lines().enumerate() {
        // Uma linha por resultado, mesmo com várias ocorrências, como no Visual Studio.
        let Some(found) = pattern.find(line) else { continue };
        let indent = line.len() - line.trim_start().len();
        let start = indent.min(found.start());
        let end =
            line.floor_char_boundary((start + MAX_LINE).max(found.end().min(start + MAX_LINE * 4)));
        let visible = |at: usize| at.clamp(start, end) - start;
        matches.push(LineMatch {
            line: number as u32,
            column: line[..found.start()].chars().count() as u32,
            text: line[start..end].to_owned(),
            highlight: visible(found.start())..visible(found.end()),
        });
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("src/A.cs", "class A\n{\n    int Desconto; // desconto\n}\n");
        write("src/b.json", "{ \"desconto\": 1 }");
        write("bin/Gerado.cs", "Desconto");
        write("logs/x.cs", "Desconto");
        write(".gitignore", "logs/\n");
        fs::write(dir.path().join("foto.png"), b"Desconto\0\x01").unwrap();
        dir
    }

    fn run(dir: &tempfile::TempDir, query: SearchQuery) -> Vec<(String, u32, u32)> {
        let roots = [dir.path().to_path_buf()];
        let results = search(&roots, &query, &HashMap::new(), &AtomicBool::new(false)).unwrap();
        let name = |path: &Path| path.file_name().unwrap().to_string_lossy().into_owned();
        results
            .files
            .iter()
            .flat_map(|file| {
                file.lines.iter().map(|line| (name(&file.path), line.line, line.column))
            })
            .collect()
    }

    fn query(text: &str) -> SearchQuery {
        SearchQuery { text: text.into(), ..Default::default() }
    }

    #[test]
    fn skips_ignored_build_output_and_binary_files() {
        let found = run(&tree(), query("desconto"));
        assert_eq!(found, [("A.cs".into(), 2, 8), ("b.json".into(), 0, 3)]);
    }

    #[test]
    fn options_narrow_the_search() {
        let dir = tree();
        let with = |change: fn(&mut SearchQuery)| {
            let mut query = query("Desc");
            change(&mut query);
            run(&dir, query).len()
        };
        assert_eq!(with(|q| q.match_case = true), 1);
        assert_eq!(with(|q| q.whole_word = true), 0);
        assert_eq!(with(|q| q.include = "*.json".into()), 1);
        assert_eq!(with(|q| (q.regex, q.text) = (true, r"^\s+int \w+;".into())), 1);
    }

    #[test]
    fn special_characters_are_literal_without_regex() {
        assert_eq!(run(&tree(), query("// desconto")).len(), 1);
        assert_eq!(run(&tree(), query(".*")).len(), 0);
    }

    #[test]
    fn invalid_queries_are_reported() {
        let search = |query: SearchQuery| {
            search(&["/".into()], &query, &HashMap::new(), &AtomicBool::new(true)).unwrap_err()
        };
        let bad = SearchQuery { regex: true, ..query("(") };
        assert!(matches!(search(bad), QueryError::Pattern(_)));
        let bad = SearchQuery { include: "{".into(), ..query("a") };
        assert!(matches!(search(bad), QueryError::Include(_)));
    }

    #[test]
    fn unsaved_text_replaces_the_file_on_disk() {
        let dir = tree();
        let unsaved = HashMap::from([(dir.path().join("src/A.cs"), "nada aqui".to_owned())]);
        let roots = [dir.path().to_path_buf()];
        let results =
            search(&roots, &query("int Desconto"), &unsaved, &AtomicBool::new(false)).unwrap();
        assert_eq!(results.matches, 0);
    }

    #[test]
    fn highlight_matches_the_trimmed_and_cut_line() {
        let long = format!("    {}é alvo", "x".repeat(3_000));
        let pattern = Regex::new("alvo").unwrap();
        for text in ["\té alvo fim", &long] {
            let found = search_text(text, &pattern);
            let LineMatch { text, highlight, .. } = &found[0];
            assert!(highlight.end <= text.len() && text.is_char_boundary(highlight.start));
        }
        let found = search_text("\té alvo fim", &pattern);
        assert_eq!(&found[0].text[found[0].highlight.clone()], "alvo");
        assert_eq!(found[0].column, 3);
    }

    #[test]
    fn list_files_omits_ignored_ones() {
        let dir = tree();
        let files = list_files(&[dir.path().to_path_buf()]);
        assert_eq!(files.len(), 3, "{files:?}");
    }
}
