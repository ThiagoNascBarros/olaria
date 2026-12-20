//! Search and filters of the solution tree: which files and folders show up, and why.
//!
//! The tree shows the items that match and every folder above them, all open, as Visual Studio's
//! Solution Explorer does while searching.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
};

/// More than this and the tree asks for a narrower search.
pub const MAX_SHOWN: usize = 5_000;

/// What the tree is narrowed to. Everything empty means the normal tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeFilter {
    /// Words that must all appear in the name, in any case and with or without accents.
    pub text: String,
    /// Files whose contents have the text ("Pesquisar dentro do conteúdo dos arquivos").
    pub contents: HashSet<PathBuf>,
    /// Only these files: the pending changes or the open tabs.
    pub only: Option<HashSet<PathBuf>>,
    /// "Escopo para este": only what is inside this folder.
    pub scope: Option<PathBuf>,
}

impl TreeFilter {
    /// Whether the tree is narrowed at all. A scope alone does not hide anything inside it.
    pub fn is_active(&self) -> bool {
        !self.words().is_empty() || self.only.is_some()
    }

    fn words(&self) -> Vec<String> {
        self.text.split_whitespace().map(fold).collect()
    }
}

/// Why an item shows up.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hit {
    /// Parts of the name to highlight, in bytes.
    pub highlight: Vec<Range<usize>>,
    /// Found by its contents, not by its name.
    pub by_contents: bool,
    /// A folder that matched by name.
    pub is_dir: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilterResult {
    /// The items that match.
    pub hits: HashMap<PathBuf, Hit>,
    /// Folders above the hits, shown open.
    pub ancestors: HashSet<PathBuf>,
    /// There were more than [`MAX_SHOWN`] hits; only the first ones are kept.
    pub truncated: bool,
}

impl FilterResult {
    /// Whether the tree shows `path`: a hit or a folder above one.
    pub fn shows(&self, path: &Path) -> bool {
        self.hits.contains_key(path) || self.ancestors.contains(path)
    }
}

/// Applies the filter to the solution's files. `roots` are the folders the files were listed
/// from: folders above them never match by name.
pub fn apply(files: &[PathBuf], roots: &[PathBuf], filter: &TreeFilter) -> FilterResult {
    let words = filter.words();
    let mut result = FilterResult::default();
    let mut seen_dirs = HashSet::new();
    let inside = |path: &Path| filter.scope.as_ref().is_none_or(|scope| path.starts_with(scope));
    let root_of = |path: &Path| roots.iter().find(|root| path.starts_with(root)).cloned();
    for file in files.iter().filter(|file| inside(file)) {
        if result.hits.len() >= MAX_SHOWN {
            result.truncated = true;
            break;
        }
        if filter.only.as_ref().is_some_and(|only| !only.contains(file)) {
            continue;
        }
        let Some(root) = root_of(file) else { continue };
        let by_name = name_of(file).and_then(|name| highlight(name, &words));
        let by_contents = filter.contents.contains(file);
        if by_name.is_some() || by_contents {
            let hit = Hit { highlight: by_name.unwrap_or_default(), by_contents, is_dir: false };
            add(&mut result, file, hit, &root);
        }
        // Folders match by name too, but not while showing only pending or open files.
        if words.is_empty() || filter.only.is_some() {
            continue;
        }
        for dir in file.ancestors().skip(1).take_while(|dir| dir.starts_with(&root) && *dir != root)
        {
            if !inside(dir) || !seen_dirs.insert(dir.to_path_buf()) {
                break;
            }
            if let Some(ranges) = name_of(dir).and_then(|name| highlight(name, &words)) {
                let hit = Hit { highlight: ranges, by_contents: false, is_dir: true };
                add(&mut result, dir, hit, &root);
            }
        }
    }
    result
}

fn add(result: &mut FilterResult, path: &Path, hit: Hit, root: &Path) {
    result.hits.insert(path.to_path_buf(), hit);
    for dir in path.ancestors().skip(1) {
        if !result.ancestors.insert(dir.to_path_buf()) || dir == root {
            break;
        }
    }
}

fn name_of(path: &Path) -> Option<&str> {
    path.file_name()?.to_str()
}

/// Where each word appears in `name`, or `None` if one of them is missing. No words: matches with
/// nothing to highlight.
pub fn highlight(name: &str, words: &[String]) -> Option<Vec<Range<usize>>> {
    let mut ranges: Vec<Range<usize>> =
        words.iter().map(|word| find_folded(name, word)).collect::<Option<_>>()?;
    ranges.sort_by_key(|range| range.start);
    Some(ranges)
}

/// First place where `word` (already folded) appears in `text`, in bytes of `text`.
fn find_folded(text: &str, word: &str) -> Option<Range<usize>> {
    let wanted: Vec<char> = word.chars().collect();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    if wanted.is_empty() || wanted.len() > chars.len() {
        return None;
    }
    (0..=chars.len() - wanted.len()).find_map(|start| {
        let window = &chars[start..start + wanted.len()];
        let same =
            window.iter().zip(&wanted).all(|((_, letter), want)| fold_char(*letter) == *want);
        let end = chars.get(start + wanted.len()).map_or(text.len(), |(at, _)| *at);
        same.then(|| chars[start].0..end)
    })
}

/// Lowercase without accents, letter by letter, so positions stay the same.
pub(crate) fn fold(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

fn fold_char(letter: char) -> char {
    let lower = letter.to_lowercase().next().unwrap_or(letter);
    match lower {
        'à'..='ä' => 'a',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ò'..='ö' => 'o',
        'ù'..='ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> (Vec<PathBuf>, Vec<PathBuf>) {
        let root = PathBuf::from("/loja");
        let files = [
            "Api/Api.csproj",
            "Api/Program.cs",
            "Api/Controllers/PedidosController.cs",
            "Api/Servicos/PedidoServico.cs",
            "Api/Servicos/Frete.cs",
            "Dominio/Dominio.csproj",
            "Dominio/Pedido.cs",
            "Dominio/Cliente.cs",
            "Testes/Testes.csproj",
            "Testes/PedidoTestes.cs",
        ]
        .iter()
        .map(|file| root.join(file))
        .collect();
        (files, vec![root])
    }

    fn sorted(paths: impl IntoIterator<Item = PathBuf>) -> Vec<String> {
        let mut paths: Vec<String> = paths
            .into_iter()
            .map(|path| path.strip_prefix("/loja").unwrap_or(&path).display().to_string())
            .collect();
        paths.sort();
        paths
    }

    fn filter(text: &str) -> TreeFilter {
        TreeFilter { text: text.into(), ..TreeFilter::default() }
    }

    #[test]
    fn matches_names_and_keeps_the_folders_above_open() {
        let (files, roots) = files();
        let result = apply(&files, &roots, &filter("pedido"));
        assert_eq!(
            sorted(result.hits.keys().cloned()),
            [
                "Api/Controllers/PedidosController.cs",
                "Api/Servicos/PedidoServico.cs",
                "Dominio/Pedido.cs",
                "Testes/PedidoTestes.cs",
            ]
        );
        assert_eq!(
            sorted(result.ancestors.iter().cloned()),
            ["", "Api", "Api/Controllers", "Api/Servicos", "Dominio", "Testes"]
        );
        let hit = &result.hits[Path::new("/loja/Api/Controllers/PedidosController.cs")];
        assert_eq!(hit.highlight, std::slice::from_ref(&(0..6)));
    }

    #[test]
    fn every_word_must_match_without_case_or_accents() {
        let (files, roots) = files();
        let result = apply(&files, &roots, &filter("SERVIÇO pedido"));
        assert_eq!(sorted(result.hits.keys().cloned()), ["Api/Servicos/PedidoServico.cs"]);
        let hit = &result.hits[Path::new("/loja/Api/Servicos/PedidoServico.cs")];
        assert_eq!(hit.highlight, [0..6, 6..13]);
    }

    #[test]
    fn highlights_in_bytes_of_accented_names() {
        assert_eq!(highlight("Configuração.cs", &[fold("acao")]), Some(Vec::from([8..14; 1])));
        assert_eq!(highlight("Pedido.cs", &[fold("frete")]), None);
    }

    #[test]
    fn folders_match_by_name() {
        let (files, roots) = files();
        let result = apply(&files, &roots, &filter("servicos"));
        assert!(result.hits[Path::new("/loja/Api/Servicos")].is_dir);
        assert!(result.ancestors.contains(Path::new("/loja/Api")));
    }

    #[test]
    fn contents_add_files_marked() {
        let (files, roots) = files();
        let mut filter = filter("frete");
        filter.contents.insert(PathBuf::from("/loja/Dominio/Pedido.cs"));
        let result = apply(&files, &roots, &filter);
        assert_eq!(
            sorted(result.hits.keys().cloned()),
            ["Api/Servicos/Frete.cs", "Dominio/Pedido.cs"]
        );
        assert!(result.hits[Path::new("/loja/Dominio/Pedido.cs")].by_contents);
        assert!(!result.hits[Path::new("/loja/Api/Servicos/Frete.cs")].by_contents);
    }

    #[test]
    fn only_set_and_text_combine() {
        let (files, roots) = files();
        let only: HashSet<PathBuf> = ["Api/Program.cs", "Dominio/Pedido.cs"]
            .iter()
            .map(|f| Path::new("/loja").join(f))
            .collect();
        let mut pending = TreeFilter { only: Some(only), ..TreeFilter::default() };
        assert_eq!(
            sorted(apply(&files, &roots, &pending).hits.keys().cloned()),
            ["Api/Program.cs", "Dominio/Pedido.cs"]
        );
        pending.text = "pedido".into();
        assert_eq!(
            sorted(apply(&files, &roots, &pending).hits.keys().cloned()),
            ["Dominio/Pedido.cs"]
        );
    }

    #[test]
    fn scope_keeps_only_what_is_inside() {
        let (files, roots) = files();
        let mut filter = filter("pedido");
        filter.scope = Some(PathBuf::from("/loja/Dominio"));
        assert_eq!(
            sorted(apply(&files, &roots, &filter).hits.keys().cloned()),
            ["Dominio/Pedido.cs"]
        );
    }

    #[test]
    fn stops_at_the_limit() {
        let root = PathBuf::from("/r");
        let files: Vec<PathBuf> =
            (0..MAX_SHOWN + 10).map(|n| root.join(format!("a{n}.cs"))).collect();
        let result = apply(&files, &[root], &filter("a"));
        assert_eq!(result.hits.len(), MAX_SHOWN);
        assert!(result.truncated);
    }

    #[test]
    fn empty_filter_is_not_active() {
        assert!(!TreeFilter::default().is_active());
        assert!(!filter("  ").is_active());
        assert!(filter("a").is_active());
    }
}
