//! Replacing in many files: the preview plan, and applying the part of it the user kept.

use std::{
    collections::HashMap,
    fs,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use regex::Captures;

use crate::editing::{
    document::{Document, DocumentError, IfChanged, hash},
    matcher::Matcher,
    replace_journal::JournalEntry,
    search::{QueryError, Readable, Scope, SearchQuery, read_searchable, scope_files},
};

/// Context shown around a match in the preview.
const CONTEXT: usize = 120;

/// The replacement text for one match.
///
/// With `regex`, `$1`, `${nome}` and `$0` bring in groups and `$$` is a `$`, as in .NET. With
/// `preserve_case`, a match that is all lowercase, all uppercase or capitalized gives its pattern
/// to the replacement.
pub fn expand(
    replacement: &str,
    captures: &Captures<'_>,
    regex: bool,
    preserve_case: bool,
) -> String {
    let expanded = match regex {
        true => expand_groups(replacement, captures),
        false => replacement.to_owned(),
    };
    match preserve_case {
        true => apply_case(captures.get(0).map_or("", |found| found.as_str()), &expanded),
        false => expanded,
    }
}

fn expand_groups(replacement: &str, captures: &Captures<'_>) -> String {
    let mut out = String::with_capacity(replacement.len());
    let mut rest = replacement;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        if let Some(after) = rest.strip_prefix('$') {
            out.push('$');
            rest = after;
            continue;
        }
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits > 0 {
            let group = rest[..digits].parse().ok().and_then(|index: usize| captures.get(index));
            match group {
                Some(group) => out.push_str(group.as_str()),
                // .NET keeps a reference to a group that does not exist as typed.
                None => out.push_str(&format!("${}", &rest[..digits])),
            }
            rest = &rest[digits..];
            continue;
        }
        if let Some(named) = rest.strip_prefix('{')
            && let Some(end) = named.find('}')
        {
            let name = &named[..end];
            let group = match name.parse::<usize>() {
                Ok(index) => captures.get(index),
                Err(_) => captures.name(name),
            };
            match group {
                Some(group) => out.push_str(group.as_str()),
                None => out.push_str(&format!("${{{name}}}")),
            }
            rest = &named[end + 1..];
            continue;
        }
        out.push('$');
    }
    out.push_str(rest);
    out
}

/// `pedido`→`encomenda`, `Pedido`→`Encomenda`, `PEDIDO`→`ENCOMENDA`, `PedidoItem` starts with a
/// capital; anything else as typed.
pub fn apply_case(found: &str, replacement: &str) -> String {
    let letters: Vec<char> = found.chars().filter(|c| c.is_alphabetic()).collect();
    let Some(first) = letters.first() else { return replacement.to_owned() };
    if letters.iter().all(|c| !c.is_uppercase()) {
        replacement.to_lowercase()
    } else if letters.len() > 1 && letters.iter().all(|c| !c.is_lowercase()) {
        replacement.to_uppercase()
    } else if first.is_uppercase() {
        // Like `PedidoItem`: the word starts capitalized, as in VS Code.
        let mut chars = replacement.chars();
        chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
    } else {
        replacement.to_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceEdit {
    /// Bytes of the planned text.
    pub range: Range<usize>,
    /// Starting at 0.
    pub line: u32,
    /// In characters, starting at 0.
    pub column: u32,
    /// The line up to the match, without indentation and cut if too long.
    pub prefix: String,
    pub before: String,
    pub after: String,
    /// The rest of the line, cut if too long.
    pub suffix: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReplace {
    pub path: PathBuf,
    /// Of the text the plan was made from, to notice changes before applying.
    pub hash_before: u64,
    pub edits: Vec<ReplaceEdit>,
}

impl FileReplace {
    pub fn enabled(&self) -> impl Iterator<Item = &ReplaceEdit> {
        self.edits.iter().filter(|edit| edit.enabled)
    }

    /// Byte edits of what is still checked.
    pub fn byte_edits(&self) -> Vec<(Range<usize>, String)> {
        self.enabled().map(|edit| (edit.range.clone(), edit.after.clone())).collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplacePlan {
    pub files: Vec<FileReplace>,
    /// Binary files and files over 10 MB.
    pub skipped: usize,
}

impl ReplacePlan {
    pub fn matches(&self) -> usize {
        self.files.iter().map(|file| file.edits.len()).sum()
    }

    pub fn enabled(&self) -> usize {
        self.files.iter().map(|file| file.enabled().count()).sum()
    }
}

/// The hash a plan records for a text.
pub fn text_hash(text: &str) -> u64 {
    hash(text.as_bytes())
}

/// The preview of every replacement in the scope.
///
/// `unsaved` carries the text being edited in open files, which takes precedence over disk.
/// Raising `cancel` stops and returns what was planned so far.
pub fn plan(
    scope: &Scope,
    query: &SearchQuery,
    replacement: &str,
    unsaved: &HashMap<PathBuf, String>,
    cancel: &AtomicBool,
) -> Result<ReplacePlan, QueryError> {
    let matcher = Matcher::compile(query)?;
    let paths = scope_files(scope, query, cancel)?;
    let mut plan = ReplacePlan::default();
    for path in paths {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let text = match unsaved.get(&path) {
            Some(text) => text.clone(),
            None => match read_searchable(&path) {
                Readable::Text(text) => normalize(text),
                Readable::Skipped => {
                    plan.skipped += 1;
                    continue;
                }
                Readable::Unreadable => continue,
            },
        };
        let selection = match scope {
            Scope::Selection(_, ranges) => Some(ranges.as_slice()),
            _ => None,
        };
        let file = plan_text(&path, &text, &matcher, replacement, selection);
        if !file.edits.is_empty() {
            plan.files.push(file);
        }
    }
    Ok(plan)
}

/// Text as the editor holds it, which is what plans and the editor's offsets refer to.
fn normalize(text: String) -> String {
    match text.contains("\r\n") {
        true => text.replace("\r\n", "\n"),
        false => text,
    }
}

/// The plan for one text. With `selection`, only matches entirely inside it count.
pub fn plan_text(
    path: &Path,
    text: &str,
    matcher: &Matcher,
    replacement: &str,
    selection: Option<&[Range<usize>]>,
) -> FileReplace {
    let inside = |range: &Range<usize>| {
        selection.is_none_or(|ranges| {
            ranges.iter().any(|area| area.start <= range.start && range.end <= area.end)
        })
    };
    let mut lines = LineIndex::new(text);
    let edits = matcher
        .replacements(text, replacement)
        .into_iter()
        .filter(|(range, _)| inside(range))
        .map(|(range, after)| {
            let (line, start) = lines.locate(range.start);
            let end = text[range.end..].find('\n').map_or(text.len(), |at| range.end + at);
            let indent =
                text[start..range.start].len() - text[start..range.start].trim_start().len();
            let prefix = &text[start + indent..range.start];
            let prefix = &prefix[prefix.ceil_char_boundary(prefix.len().saturating_sub(CONTEXT))..];
            let suffix = &text[range.end..end];
            ReplaceEdit {
                line,
                column: text[start..range.start].chars().count() as u32,
                prefix: prefix.to_owned(),
                before: text[range.clone()].to_owned(),
                after,
                suffix: suffix[..suffix.floor_char_boundary(CONTEXT)].to_owned(),
                enabled: true,
                range,
            }
        })
        .collect();
    FileReplace { path: path.to_path_buf(), hash_before: text_hash(text), edits }
}

/// Line of each offset, for offsets that only grow.
struct LineIndex<'t> {
    text: &'t str,
    line: u32,
    start: usize,
}

impl<'t> LineIndex<'t> {
    fn new(text: &'t str) -> Self {
        Self { text, line: 0, start: 0 }
    }

    /// Line number and where it starts.
    fn locate(&mut self, offset: usize) -> (u32, usize) {
        while let Some(at) = self.text[self.start..offset].find('\n') {
            self.start += at + 1;
            self.line += 1;
        }
        (self.line, self.start)
    }
}

/// Applies byte edits to a text, from the end so earlier offsets stay valid.
pub fn apply_edits(text: &str, edits: &[(Range<usize>, String)]) -> String {
    let mut sorted: Vec<_> = edits.iter().collect();
    sorted.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut result = text.to_owned();
    for (range, new_text) in sorted {
        result.replace_range(range.clone(), new_text);
    }
    result
}

/// Files whose current text is no longer the one the plan was made from.
pub fn changed_since(plan: &ReplacePlan, current: impl Fn(&Path) -> Option<u64>) -> Vec<PathBuf> {
    plan.files
        .iter()
        .filter(|file| current(&file.path).is_some_and(|hash| hash != file.hash_before))
        .map(|file| file.path.clone())
        .collect()
}

/// Current hash of a closed file, in the plan's terms.
pub fn disk_hash(path: &Path) -> Option<u64> {
    match read_searchable(path) {
        Readable::Text(text) => Some(text_hash(&normalize(text))),
        _ => None,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    #[error("{} mudou depois da prévia.", .0.display())]
    Changed(PathBuf),
    #[error(transparent)]
    Document(#[from] DocumentError),
}

/// Replaces in a closed file, keeping its encoding and line endings, and returns what undoes it.
pub fn apply_to_file(file: &FileReplace) -> Result<JournalEntry, ApplyError> {
    let io = |source| DocumentError::Io { path: file.path.clone(), source };
    let before = fs::read(&file.path).map_err(io)?;
    let (mut document, text) = Document::open(&file.path)?;
    if text_hash(&text) != file.hash_before || hash(&before) != document.disk_hash() {
        return Err(ApplyError::Changed(file.path.clone()));
    }
    let changed = apply_edits(&text, &file.byte_edits());
    document.save(&changed, IfChanged::Fail)?;
    Ok(JournalEntry { path: file.path.clone(), before, after_hash: document.disk_hash() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replace(query: SearchQuery, text: &str, replacement: &str) -> String {
        let matcher = Matcher::compile(&query).unwrap();
        apply_edits(text, &matcher.replacements(text, replacement))
    }

    fn query(text: &str) -> SearchQuery {
        SearchQuery { text: text.into(), ..Default::default() }
    }

    #[test]
    fn groups_expand_like_dotnet() {
        let regex = |text: &str| SearchQuery { regex: true, match_case: true, ..query(text) };
        assert_eq!(
            replace(regex(r"Pedido(\w*)"), "PedidoItem Pedido", "Encomenda$1"),
            "EncomendaItem Encomenda"
        );
        assert_eq!(replace(regex(r"(?<a>\d+)-(\d+)"), "1-2", "${a}+$2=$0"), "1+2=1-2");
        assert_eq!(replace(regex(r"x"), "x", "$$1 $9 ${nada} $"), "$1 $9 ${nada} $");
        // Without regex, `$1` is plain text.
        assert_eq!(replace(query("x"), "x", "$1"), "$1");
    }

    #[test]
    fn preserve_case_follows_each_match() {
        let preserve = SearchQuery { preserve_case: true, ..query("pedido") };
        assert_eq!(
            replace(preserve, "pedido Pedido PEDIDO pEDido", "encomenda"),
            "encomenda Encomenda ENCOMENDA encomenda"
        );
        assert_eq!(apply_case("pEDido", "Encomenda"), "Encomenda");
        assert_eq!(apply_case("123", "Abc"), "Abc");
        assert_eq!(apply_case("A", "nome"), "Nome");
        assert_eq!(apply_case("PedidoItem", "encomendaItem"), "EncomendaItem");
    }

    #[test]
    fn plan_text_describes_each_line_and_respects_selection() {
        let text = "class Pedido\n{\n    // Pedido antigo\n}\n";
        let matcher = Matcher::compile(&query("Pedido")).unwrap();
        let file = plan_text(Path::new("a.cs"), text, &matcher, "Encomenda", None);
        let lines: Vec<_> = file
            .edits
            .iter()
            .map(|e| {
                (
                    e.line,
                    e.column,
                    e.prefix.as_str(),
                    e.before.as_str(),
                    e.after.as_str(),
                    e.suffix.as_str(),
                )
            })
            .collect();
        assert_eq!(
            lines,
            [
                (0, 6, "class ", "Pedido", "Encomenda", ""),
                (2, 7, "// ", "Pedido", "Encomenda", " antigo")
            ]
        );
        let area = 13..text.len();
        let selected = plan_text(Path::new("a.cs"), text, &matcher, "E", Some(&[area]));
        assert_eq!(selected.edits.len(), 1);
        assert_eq!(selected.edits[0].line, 2);
    }

    #[test]
    fn unchecked_edits_are_left_alone() {
        let text = "a a a";
        let matcher = Matcher::compile(&query("a")).unwrap();
        let mut file = plan_text(Path::new("x"), text, &matcher, "b", None);
        file.edits[1].enabled = false;
        assert_eq!(apply_edits(text, &file.byte_edits()), "b a b");
    }

    #[test]
    fn applying_keeps_line_endings_and_refuses_a_changed_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("A.cs");
        fs::write(&path, "\u{feff}Pedido\r\nPedido\r\n").unwrap();
        let scope = Scope::Document(path.clone());
        let none = AtomicBool::new(false);
        let plan = plan(&scope, &query("Pedido"), "Encomenda", &HashMap::new(), &none).unwrap();
        assert_eq!(plan.matches(), 2);
        let entry = apply_to_file(&plan.files[0]).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}Encomenda\r\nEncomenda\r\n");
        assert_eq!(entry.before, "\u{feff}Pedido\r\nPedido\r\n".as_bytes());

        // The plan was made from the old text: applying it again must not write anything.
        assert!(matches!(apply_to_file(&plan.files[0]), Err(ApplyError::Changed(_))));
        assert_eq!(changed_since(&plan, disk_hash), [path]);
    }

    #[test]
    fn plan_counts_skipped_files_and_uses_unsaved_text() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.cs"), "alvo").unwrap();
        fs::write(dir.path().join("b.cs"), "alvo").unwrap();
        fs::write(dir.path().join("c.bin"), b"alvo\0").unwrap();
        let unsaved = HashMap::from([(dir.path().join("b.cs"), "nada".to_owned())]);
        let scope = Scope::Folder(dir.path().to_path_buf());
        let plan = plan(&scope, &query("alvo"), "x", &unsaved, &AtomicBool::new(false)).unwrap();
        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.skipped, 1);
    }
}
