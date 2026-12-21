//! Lists and searches the files of a solution, honoring `.gitignore`.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use ignore::{
    WalkBuilder,
    overrides::{Override, OverrideBuilder},
};

use crate::{
    dotnet::solution::Solution,
    editing::{document::decode_text, matcher::Matcher},
};

const MAX_MATCHES: usize = 2_000;
const MAX_FILES: usize = 100_000;
/// A line in a generated file can be megabytes long; the panel shows only the start.
const MAX_LINE: usize = 400;
/// Larger files are skipped by searches, as generated or data files.
const MAX_SEARCH_BYTES: u64 = 10 * 1024 * 1024;
/// A null byte in this many first bytes marks a binary file.
const BINARY_PROBE: usize = 8 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum QueryError {
    #[error("{0}")]
    Pattern(String),
    #[error("Filtro de arquivos inválido: {0}")]
    Include(String),
    #[error("Digite o que procurar.")]
    Empty,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub regex: bool,
    /// When replacing, gives each match's capitalization to the replacement.
    pub preserve_case: bool,
    /// Patterns separated by commas, semicolons or spaces, like `*.cs; *.json`. A pattern that
    /// starts with `!` excludes, like `!*.Designer.cs`.
    pub include: String,
    /// Patterns to leave out, like `*.Designer.cs`.
    pub exclude: String,
}

/// Where to look.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Document(PathBuf),
    /// Only inside these byte ranges of the document.
    Selection(PathBuf, Vec<std::ops::Range<usize>>),
    OpenDocuments(Vec<PathBuf>),
    /// The project's folder.
    Project(PathBuf),
    /// The folders from [`roots`].
    Solution(Vec<PathBuf>),
    Folder(PathBuf),
}

impl Scope {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Document(_) => "Documento atual",
            Self::Selection(..) => "Seleção",
            Self::OpenDocuments(_) => "Todos os documentos abertos",
            Self::Project(_) => "Projeto atual",
            Self::Solution(_) => "Solução inteira",
            Self::Folder(_) => "Pasta",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatches {
    pub path: PathBuf,
    pub lines: Vec<LineMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMatch {
    /// Starting at 0.
    pub line: u32,
    /// In characters, starting at 0.
    pub column: u32,
    /// The line without indentation, cut if it is too long.
    pub text: String,
    /// Part of `text` to highlight, in bytes.
    pub highlight: std::ops::Range<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub files: Vec<FileMatches>,
    pub matches: usize,
    /// The search stopped on reaching the result limit.
    pub truncated: bool,
    /// Binary files and files over 10 MB that were not searched.
    pub skipped: usize,
}

/// Folders to search: the root and the projects that live outside it.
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
    // Without `require_git`, `.gitignore` applies even before `git init`.
    builder.require_git(false).filter_entry(|entry| {
        let is_output = matches!(entry.file_name().to_str(), Some("bin" | "obj" | "node_modules"));
        !(is_output && entry.depth() > 0 && entry.path().is_dir())
    });
    Some(builder)
}

/// All files, for "Go to file".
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

/// The file type filter: patterns to include, and `!` ones or the exclude field to leave out.
fn file_filter(root: &Path, query: &SearchQuery) -> Result<Override, QueryError> {
    let mut overrides = OverrideBuilder::new(root);
    let split = |text: &str| {
        text.split([',', ' ', ';'])
            .filter(|glob| !glob.is_empty() && *glob != "!")
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let excluded = split(&query.exclude).into_iter().map(|glob| match glob.starts_with('!') {
        true => glob,
        false => format!("!{glob}"),
    });
    for glob in split(&query.include).into_iter().chain(excluded) {
        overrides.add(&glob).map_err(|error| QueryError::Include(error.to_string()))?;
    }
    overrides.build().map_err(|error| QueryError::Include(error.to_string()))
}

/// The files of a scope that pass the file type filter, in path order.
pub fn scope_files(
    scope: &Scope,
    query: &SearchQuery,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>, QueryError> {
    let roots = match scope {
        // The current document is searched whatever its type, as in Visual Studio.
        Scope::Document(path) | Scope::Selection(path, _) => return Ok(vec![path.clone()]),
        Scope::OpenDocuments(paths) => {
            let filter = file_filter(Path::new("/"), query)?;
            let mut paths: Vec<_> = paths
                .iter()
                .filter(|path| !filter.matched(path, false).is_ignore())
                .cloned()
                .collect();
            paths.sort();
            paths.dedup();
            return Ok(paths);
        }
        Scope::Project(dir) | Scope::Folder(dir) => vec![dir.clone()],
        Scope::Solution(roots) => roots.clone(),
    };
    let Some(mut walker) = walker(&roots) else { return Ok(Vec::new()) };
    walker.overrides(file_filter(&roots[0], query)?);
    let mut files = Vec::new();
    for entry in walker.build().flatten() {
        if cancel.load(Ordering::Relaxed) || files.len() >= MAX_FILES {
            break;
        }
        if entry.file_type().is_some_and(|kind| kind.is_file()) {
            files.push(entry.into_path());
        }
    }
    files.sort();
    Ok(files)
}

/// Searches all text files of the solution's folders.
///
/// `unsaved` carries the text being edited in open files, which takes precedence over disk. Raising
/// `cancel` stops the search and returns what has been found so far.
pub fn search(
    roots: &[PathBuf],
    query: &SearchQuery,
    unsaved: &HashMap<PathBuf, String>,
    cancel: &AtomicBool,
) -> Result<SearchResults, QueryError> {
    search_in(&Scope::Solution(roots.to_vec()), query, unsaved, cancel)
}

/// Like [`search`], in any scope.
pub fn search_in(
    scope: &Scope,
    query: &SearchQuery,
    unsaved: &HashMap<PathBuf, String>,
    cancel: &AtomicBool,
) -> Result<SearchResults, QueryError> {
    if query.text.is_empty() {
        return Ok(SearchResults::default());
    }
    let matcher = Matcher::compile(query)?;
    let paths = scope_files(scope, query, cancel)?;
    let selection = match scope {
        Scope::Selection(_, ranges) => Some(ranges.as_slice()),
        _ => None,
    };

    let (found, count, skipped) =
        (Mutex::new(Vec::new()), AtomicUsize::new(0), AtomicUsize::new(0));
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, |count| count.get().min(8));
    std::thread::scope(|threads| {
        for _ in 0..workers {
            threads.spawn(|| {
                loop {
                    if cancel.load(Ordering::Relaxed)
                        || count.load(Ordering::Relaxed) >= MAX_MATCHES
                    {
                        return;
                    }
                    let Some(path) = paths.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        return;
                    };
                    let text = match unsaved.get(path) {
                        Some(text) => text.clone(),
                        None => match read_searchable(path) {
                            Readable::Text(text) => text,
                            Readable::Skipped => {
                                skipped.fetch_add(1, Ordering::Relaxed);
                                continue;
                            }
                            Readable::Unreadable => continue,
                        },
                    };
                    let lines = search_text(&text, &matcher, selection);
                    if !lines.is_empty() {
                        count.fetch_add(lines.len(), Ordering::Relaxed);
                        let file = FileMatches { path: path.clone(), lines };
                        found.lock().unwrap_or_else(PoisonError::into_inner).push(file);
                    }
                }
            });
        }
    });

    let mut files = found.into_inner().unwrap_or_else(PoisonError::into_inner);
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let matches = files.iter().map(|file| file.lines.len()).sum();
    let skipped = skipped.into_inner();
    Ok(SearchResults { files, matches, truncated: matches >= MAX_MATCHES, skipped })
}

pub(crate) enum Readable {
    Text(String),
    /// Binary, or over 10 MB.
    Skipped,
    /// Gone, unreadable, or in an encoding Olaria does not read.
    Unreadable,
}

pub(crate) fn read_searchable(path: &Path) -> Readable {
    let Ok(metadata) = fs::metadata(path) else { return Readable::Unreadable };
    if metadata.len() > MAX_SEARCH_BYTES {
        return Readable::Skipped;
    }
    let Ok(bytes) = fs::read(path) else { return Readable::Unreadable };
    let is_utf16 = bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]);
    if !is_utf16 && bytes[..bytes.len().min(BINARY_PROBE)].contains(&0) {
        return Readable::Skipped;
    }
    match decode_text(&bytes) {
        Some(text) => Readable::Text(text),
        None => Readable::Unreadable,
    }
}

fn search_text(
    text: &str,
    matcher: &Matcher,
    selection: Option<&[std::ops::Range<usize>]>,
) -> Vec<LineMatch> {
    let inside = |range: &std::ops::Range<usize>| {
        selection.is_none_or(|areas| {
            areas.iter().any(|area| area.start <= range.start && range.end <= area.end)
        })
    };
    let mut matches: Vec<LineMatch> = Vec::new();
    let (mut line_number, mut line_start) = (0u32, 0usize);
    for found in matcher.find_all(text).into_iter().filter(inside) {
        while let Some(at) = text[line_start..found.start].find('\n') {
            line_start += at + 1;
            line_number += 1;
        }
        // One line per result, even with several matches, as in Visual Studio.
        if matches.last().is_some_and(|last| last.line == line_number) {
            continue;
        }
        let line_end = text[line_start..].find('\n').map_or(text.len(), |at| line_start + at);
        let line = text[line_start..line_end].trim_end_matches('\r');
        let (start_in_line, end_in_line) =
            (found.start - line_start, (found.end - line_start).min(line.len()));
        let indent = line.len() - line.trim_start().len();
        let start = indent.min(start_in_line);
        let end =
            line.floor_char_boundary((start + MAX_LINE).max(end_in_line.min(start + MAX_LINE * 4)));
        let visible = |at: usize| at.clamp(start, end) - start;
        matches.push(LineMatch {
            line: line_number,
            column: line[..start_in_line].chars().count() as u32,
            text: line[start..end].to_owned(),
            highlight: visible(start_in_line)..visible(end_in_line),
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
        let pattern = Matcher::compile(&query("alvo")).unwrap();
        for text in ["\té alvo fim", &long] {
            let found = search_text(text, &pattern, None);
            let LineMatch { text, highlight, .. } = &found[0];
            assert!(highlight.end <= text.len() && text.is_char_boundary(highlight.start));
        }
        let found = search_text("\té alvo fim", &pattern, None);
        assert_eq!(&found[0].text[found[0].highlight.clone()], "alvo");
        assert_eq!(found[0].column, 3);
    }

    #[test]
    fn list_files_omits_ignored_ones() {
        let dir = tree();
        let files = list_files(&[dir.path().to_path_buf()]);
        assert_eq!(files.len(), 3, "{files:?}");
    }

    #[test]
    fn skipped_files_are_counted() {
        let dir = tree();
        fs::write(dir.path().join("grande.txt"), "Desconto ".repeat(1_200_000)).unwrap();
        let roots = [dir.path().to_path_buf()];
        let results =
            search(&roots, &query("desconto"), &HashMap::new(), &AtomicBool::new(false)).unwrap();
        assert_eq!(results.skipped, 2, "a imagem e o arquivo de mais de 10 MB");
        assert_eq!(results.matches, 2);
    }

    #[test]
    fn exclusions_and_scopes_narrow_the_files() {
        let dir = tree();
        let cancel = AtomicBool::new(false);
        let files = |scope: Scope, include: &str, exclude: &str| {
            let query =
                SearchQuery { include: include.into(), exclude: exclude.into(), ..query("x") };
            let name = |path: PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
            scope_files(&scope, &query, &cancel).unwrap().into_iter().map(name).collect::<Vec<_>>()
        };
        let all = Scope::Folder(dir.path().to_path_buf());
        assert_eq!(files(all.clone(), "", "*.json"), ["foto.png", "A.cs"]);
        assert_eq!(files(all.clone(), "*.cs; !A.cs", ""), Vec::<String>::new());
        assert_eq!(files(all, "*.cs,*.json", ""), ["A.cs", "b.json"]);
        let a = dir.path().join("src/A.cs");
        let b = dir.path().join("src/b.json");
        assert_eq!(files(Scope::OpenDocuments(vec![b.clone(), a.clone()]), "*.cs", ""), ["A.cs"]);
        assert_eq!(
            files(Scope::Document(b), "*.cs", ""),
            ["b.json"],
            "o documento atual não filtra"
        );
    }

    #[test]
    fn selection_scope_only_finds_inside_the_area() {
        let dir = tree();
        let path = dir.path().join("src/A.cs");
        let text = fs::read_to_string(&path).unwrap();
        let start = text.find("int").unwrap();
        let after = start..text.len();
        let scope = Scope::Selection(path, vec![after]);
        let query = query("desconto");
        let results = search_in(&scope, &query, &HashMap::new(), &AtomicBool::new(false)).unwrap();
        assert_eq!(results.matches, 1);
        let before = 0..start;
        let outside = Scope::Selection(dir.path().join("src/A.cs"), vec![before]);
        let results =
            search_in(&outside, &query, &HashMap::new(), &AtomicBool::new(false)).unwrap();
        assert_eq!(results.matches, 0);
    }
}
