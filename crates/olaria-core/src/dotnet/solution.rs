//! Reading solutions (`.slnx`, `.sln`), standalone projects and folders.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs, io,
    path::{Component, Path, PathBuf},
};

/// GUID the `.sln` format uses to mark a solution folder.
const SOLUTION_FOLDER: &str = "2150E333-8FDC-42A3-9474-1A3956D46DE8";

#[derive(Debug, thiserror::Error)]
pub enum SolutionError {
    #[error("Não foi possível ler {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{} não é uma solução válida: {message}", path.display())]
    Invalid { path: PathBuf, message: String },
    #[error("A Olaria abre arquivos .sln, .slnx, .slnf e .csproj, e {} não é um deles.", .0.display())]
    Unsupported(PathBuf),
    #[error(transparent)]
    Filter(#[from] super::solution_filter::FilterError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolutionKind {
    Solution,
    Project,
    Folder,
}

/// What is open in the IDE.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Solution {
    pub name: String,
    /// File or folder the user opened.
    pub path: PathBuf,
    pub root: PathBuf,
    pub kind: SolutionKind,
    /// Empty when `kind` is [`SolutionKind::Folder`].
    pub items: Vec<SolutionItem>,
    /// For a solution filter (`.slnf`, the `path`): the solution it filters.
    pub base: Option<PathBuf>,
    /// Projects that are not loaded: left out by the filter or by "Descarregar projeto".
    pub unloaded: BTreeSet<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SolutionItem {
    Folder { name: String, items: Vec<SolutionItem> },
    Project(Project),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub file: PathBuf,
    /// `false` when the solution references a project that is not on disk.
    pub exists: bool,
}

impl Project {
    fn new(root: &Path, relative: &str) -> Self {
        let file = normalize(&root.join(relative.replace('\\', "/")));
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        Self { name, exists: file.is_file(), file }
    }

    pub fn dir(&self) -> &Path {
        self.file.parent().unwrap_or(&self.file)
    }
}

impl Solution {
    /// Opens a `.slnx`, `.sln` or `.csproj` file, or a folder.
    pub fn open(path: &Path) -> Result<Self, SolutionError> {
        let io_error = |source| SolutionError::Io { path: path.to_path_buf(), source };
        let path = std::path::absolute(path).map_err(io_error)?;
        let metadata = fs::metadata(&path).map_err(io_error)?;

        if metadata.is_dir() {
            let name = path.file_name().unwrap_or(path.as_os_str());
            return Ok(Self {
                name: name.to_string_lossy().into_owned(),
                root: path.clone(),
                path,
                kind: SolutionKind::Folder,
                items: Vec::new(),
                base: None,
                unloaded: BTreeSet::new(),
            });
        }

        let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let root = path.parent().unwrap_or(Path::new("/")).to_path_buf();
        let invalid = |message: String| SolutionError::Invalid { path: path.clone(), message };
        let read = || match fs::read(&path) {
            Ok(bytes) => {
                Ok(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_owned())
            }
            Err(source) => Err(SolutionError::Io { path: path.clone(), source }),
        };

        if extension == "slnf" {
            let filter = super::solution_filter::SolutionFilter::read(&path)?;
            let mut solution = Self::open(&filter.solution)?;
            solution.unloaded = solution
                .projects()
                .into_iter()
                .map(|project| project.file.clone())
                .filter(|file| !filter.projects.contains(file))
                .collect();
            solution.name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            solution.base = Some(filter.solution);
            solution.path = path;
            return Ok(solution);
        }
        let (kind, items) = match extension.as_str() {
            "slnx" => (SolutionKind::Solution, parse_slnx(&read()?, &root).map_err(invalid)?),
            "sln" => (SolutionKind::Solution, parse_sln(&read()?, &root).map_err(invalid)?),
            "csproj" => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let project = Project { name, file: path.clone(), exists: true };
                (SolutionKind::Project, vec![SolutionItem::Project(project)])
            }
            _ => return Err(SolutionError::Unsupported(path)),
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        Ok(Self { name, path, root, kind, items, base: None, unloaded: BTreeSet::new() })
    }

    /// The `.sln` or `.slnx` behind what was opened: the filter's solution for a `.slnf`.
    pub fn solution_file(&self) -> &Path {
        self.base.as_deref().unwrap_or(&self.path)
    }

    pub fn is_loaded(&self, project: &Path) -> bool {
        !self.unloaded.contains(project)
    }

    /// All projects, from any solution folder.
    pub fn projects(&self) -> Vec<&Project> {
        fn visit<'a>(items: &'a [SolutionItem], found: &mut Vec<&'a Project>) {
            for item in items {
                match item {
                    SolutionItem::Folder { items, .. } => visit(items, found),
                    SolutionItem::Project(project) => found.push(project),
                }
            }
        }
        let mut found = Vec::new();
        visit(&self.items, &mut found);
        found
    }
}

fn parse_slnx(text: &str, root: &Path) -> Result<Vec<SolutionItem>, String> {
    let document = roxmltree::Document::parse(text).map_err(|error| error.to_string())?;
    let solution = document.root_element();
    if !solution.has_tag_name("Solution") {
        return Err("falta o elemento Solution".into());
    }
    let mut items = Vec::new();
    for node in solution.children() {
        if node.has_tag_name("Project") {
            let path = node.attribute("Path").ok_or("há um Project sem o atributo Path")?;
            items.push(SolutionItem::Project(Project::new(root, path)));
        } else if node.has_tag_name("Folder") {
            // Folders are listed in sequence, and the nesting is in the name: "/src/api/".
            let name = node.attribute("Name").ok_or("há um Folder sem o atributo Name")?;
            let mut level = &mut items;
            for part in name.split('/').filter(|part| !part.is_empty()) {
                level = folder_entry(level, part);
            }
            for project in node.children().filter(|child| child.has_tag_name("Project")) {
                let path = project.attribute("Path").ok_or("há um Project sem o atributo Path")?;
                level.push(SolutionItem::Project(Project::new(root, path)));
            }
        }
    }
    sort_items(&mut items);
    Ok(items)
}

/// Returns the items of folder `name`, creating it if it does not exist yet.
fn folder_entry<'a>(items: &'a mut Vec<SolutionItem>, name: &str) -> &'a mut Vec<SolutionItem> {
    let is_match =
        |item: &SolutionItem| matches!(item, SolutionItem::Folder { name: n, .. } if n == name);
    let index = items.iter().position(is_match).unwrap_or_else(|| {
        items.push(SolutionItem::Folder { name: name.to_owned(), items: Vec::new() });
        items.len() - 1
    });
    match &mut items[index] {
        SolutionItem::Folder { items, .. } => items,
        SolutionItem::Project(_) => unreachable!("o índice acima é sempre de uma pasta"),
    }
}

struct SlnEntry {
    id: String,
    name: String,
    path: String,
    is_folder: bool,
}

fn parse_sln(text: &str, root: &Path) -> Result<Vec<SolutionItem>, String> {
    if !text.contains("Microsoft Visual Studio Solution File") {
        return Err("falta o cabeçalho do Visual Studio".into());
    }
    let mut entries = Vec::new();
    let mut parents = HashMap::new();
    let mut in_nested = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with("Project(") {
            entries.push(parse_sln_project(line).ok_or_else(|| format!("linha inválida: {line}"))?);
        } else if line.starts_with("GlobalSection(NestedProjects)") {
            in_nested = true;
        } else if line.starts_with("EndGlobalSection") {
            in_nested = false;
        } else if in_nested && let Some((child, parent)) = line.split_once('=') {
            parents.insert(guid(child), guid(parent));
        }
    }

    let known: HashSet<&str> =
        entries.iter().filter(|entry| entry.is_folder).map(|entry| entry.id.as_str()).collect();
    let mut children: HashMap<Option<&str>, Vec<&SlnEntry>> = HashMap::new();
    for entry in &entries {
        let parent = parents.get(&entry.id).map(String::as_str).filter(|id| known.contains(id));
        children.entry(parent).or_default().push(entry);
    }
    let mut visited = HashSet::new();
    let mut items = build_level(None, &children, &mut visited, root);
    // Folders nested in a cycle are not reachable from the root. Better to show them than to lose them.
    for entry in &entries {
        if visited.insert(entry.id.as_str()) {
            items.push(to_item(entry, &children, &mut visited, root));
        }
    }
    sort_items(&mut items);
    Ok(items)
}

fn build_level<'a>(
    parent: Option<&str>,
    children: &HashMap<Option<&str>, Vec<&'a SlnEntry>>,
    visited: &mut HashSet<&'a str>,
    root: &Path,
) -> Vec<SolutionItem> {
    let mut items = Vec::new();
    for entry in children.get(&parent).into_iter().flatten().copied() {
        if visited.insert(entry.id.as_str()) {
            items.push(to_item(entry, children, visited, root));
        }
    }
    items
}

fn to_item<'a>(
    entry: &'a SlnEntry,
    children: &HashMap<Option<&str>, Vec<&'a SlnEntry>>,
    visited: &mut HashSet<&'a str>,
    root: &Path,
) -> SolutionItem {
    if entry.is_folder {
        let items = build_level(Some(&entry.id), children, visited, root);
        return SolutionItem::Folder { name: entry.name.clone(), items };
    }
    SolutionItem::Project(Project { name: entry.name.clone(), ..Project::new(root, &entry.path) })
}

/// `Project("{type}") = "Name", "path\App.csproj", "{id}"`
fn parse_sln_project(line: &str) -> Option<SlnEntry> {
    let mut quoted = line.split('"').skip(1).step_by(2);
    let kind = quoted.next()?;
    let (name, path, id) = (quoted.next()?, quoted.next()?, quoted.next()?);
    Some(SlnEntry {
        id: guid(id),
        name: name.to_owned(),
        path: path.to_owned(),
        is_folder: guid(kind) == SOLUTION_FOLDER,
    })
}

fn guid(text: &str) -> String {
    text.trim().trim_matches(['{', '}']).to_uppercase()
}

fn sort_items(items: &mut [SolutionItem]) {
    let key = |item: &SolutionItem| match item {
        SolutionItem::Folder { name, .. } => (0, name.to_lowercase()),
        SolutionItem::Project(project) => (1, project.name.to_lowercase()),
    };
    items.sort_by_cached_key(key);
    for item in items {
        if let SolutionItem::Folder { items, .. } = item {
            sort_items(items);
        }
    }
}

/// Resolves `.` and `..` without touching the disk, for project paths that may not exist.
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other),
        }
    }
    result
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    /// Normally hidden: shown only by "Mostrar todos os arquivos", in gray.
    pub hidden: bool,
}

/// Lists a folder, with subfolders first.
///
/// Hides names starting with a dot and, next to a `.csproj`, the `bin` and `obj` folders, unless
/// `show_all` asks for them (they come marked as hidden). Reads one level at a time, so huge
/// folders and cyclic links do not hang the tree.
pub fn list_dir_with(path: &Path, show_all: bool) -> io::Result<Vec<DirEntry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        // `is_dir` follows the link; a broken link shows up as a file.
        let is_dir = path.is_dir();
        // The rules of the code are part of it, as in Visual Studio.
        let hidden = name.starts_with('.') && name != ".editorconfig";
        entries.push(DirEntry { name, path, is_dir, hidden });
    }
    let is_project =
        entries.iter().any(|e| !e.is_dir && e.name.to_lowercase().ends_with(".csproj"));
    if is_project {
        for entry in &mut entries {
            entry.hidden |= entry.is_dir && matches!(entry.name.as_str(), "bin" | "obj");
        }
    }
    if !show_all {
        entries.retain(|e| !e.hidden);
    }
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase(), e.name.clone()));
    Ok(entries)
}

/// [`list_dir_with`] without the hidden items.
pub fn list_dir(path: &Path) -> io::Result<Vec<DirEntry>> {
    list_dir_with(path, false)
}

/// Solutions in a folder and a few levels below, the ones closest to the top first.
pub fn solutions_in(folder: &Path) -> Vec<PathBuf> {
    let walker = ignore::WalkBuilder::new(folder).max_depth(Some(4)).build();
    let files = walker.flatten().filter(|entry| {
        let extension = entry.path().extension();
        entry.file_type().is_some_and(|kind| kind.is_file())
            && extension.is_some_and(|it| it == "sln" || it == "slnx")
    });
    let mut found: Vec<_> = files.map(|entry| (entry.depth(), entry.into_path())).collect();
    found.sort();
    found.into_iter().map(|(_, path)| path).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(items: &[SolutionItem]) -> Vec<String> {
        let mut lines = Vec::new();
        for item in items {
            match item {
                SolutionItem::Folder { name, items } => {
                    lines.push(format!("{name}/"));
                    lines.extend(outline(items).into_iter().map(|line| format!("{name}/{line}")));
                }
                SolutionItem::Project(project) => lines.push(project.name.clone()),
            }
        }
        lines
    }

    #[test]
    fn slnx_builds_nested_folders() {
        let text = r#"<Solution>
            <Configurations><Platform Name="x64" /></Configurations>
            <Folder Name="/src/"><Project Path="src\Api\Api.csproj" /></Folder>
            <Folder Name="/src/libs/"><Project Path="src/libs/Util.csproj" Type="C#" /></Folder>
            <Project Path="App.csproj" />
        </Solution>"#;
        let items = parse_slnx(text, Path::new("/r")).unwrap();
        assert_eq!(outline(&items), ["src/", "src/libs/", "src/libs/Util", "src/Api", "App"]);
    }

    #[test]
    fn backslash_and_parent_paths_are_normalized() {
        let project = Project::new(Path::new("/r/sol"), r"..\lib\.\Lib.csproj");
        assert_eq!(project.file, Path::new("/r/lib/Lib.csproj"));
        assert!(!project.exists);
    }

    const SLN: &str = r#"
Microsoft Visual Studio Solution File, Format Version 12.00
Project("{2150E333-8FDC-42A3-9474-1A3956D46DE8}") = "src", "src", "{AAAA}"
EndProject
Project("{FAE04EC0-301F-11D3-BF4B-00C04F79EFBC}") = "Loja.Api", "src\Loja.Api\Loja.Api.csproj", "{bbbb}"
EndProject
Project("{FAE04EC0-301F-11D3-BF4B-00C04F79EFBC}") = "Solto", "Solto.csproj", "{CCCC}"
EndProject
Global
	GlobalSection(SolutionProperties) = preSolution
		HideSolutionNode = FALSE
	EndGlobalSection
	GlobalSection(NestedProjects) = preSolution
		{BBBB} = {AAAA}
	EndGlobalSection
EndGlobal
"#;

    #[test]
    fn sln_nests_projects_in_solution_folders() {
        let items = parse_sln(SLN, Path::new("/r")).unwrap();
        assert_eq!(outline(&items), ["src/", "src/Loja.Api", "Solto"]);
    }

    #[test]
    fn sln_with_cyclic_folders_still_lists_everything() {
        let text = SLN.replace("{BBBB} = {AAAA}", "{BBBB} = {AAAA}\n{AAAA} = {AAAA}");
        let items = parse_sln(&text, Path::new("/r")).unwrap();
        assert_eq!(outline(&items), ["src/", "src/Loja.Api", "Solto"]);
    }

    #[test]
    fn invalid_files_are_reported() {
        assert!(parse_sln("oi", Path::new("/")).is_err());
        assert!(parse_slnx("<Solution>", Path::new("/")).is_err());
        assert!(parse_slnx("<Projeto/>", Path::new("/")).is_err());
    }

    #[test]
    fn open_rejects_unknown_extension() {
        let file = tempfile::Builder::new().suffix(".txt").tempfile().unwrap();
        assert!(matches!(Solution::open(file.path()), Err(SolutionError::Unsupported(_))));
    }

    #[test]
    fn list_dir_hides_build_output_only_beside_a_project() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["bin", "obj", "Zeta", ".git"] {
            fs::create_dir(dir.path().join(name)).unwrap();
        }
        fs::write(dir.path().join("alfa.cs"), "").unwrap();
        let names = || -> Vec<String> {
            list_dir(dir.path()).unwrap().into_iter().map(|entry| entry.name).collect()
        };
        assert_eq!(names(), ["bin", "obj", "Zeta", "alfa.cs"]);

        fs::write(dir.path().join("App.csproj"), "").unwrap();
        assert_eq!(names(), ["Zeta", "alfa.cs", "App.csproj"]);
    }

    #[test]
    fn show_all_lists_the_hidden_items_marked() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["bin", "obj", "Zeta", ".vs"] {
            fs::create_dir(dir.path().join(name)).unwrap();
        }
        fs::write(dir.path().join("App.csproj"), "").unwrap();
        let entries = list_dir_with(dir.path(), true).unwrap();
        let shown: Vec<(&str, bool)> =
            entries.iter().map(|entry| (entry.name.as_str(), entry.hidden)).collect();
        assert_eq!(
            shown,
            [(".vs", true), ("bin", true), ("obj", true), ("Zeta", false), ("App.csproj", false)]
        );
    }

    #[test]
    fn list_dir_reads_links_without_descending() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(dir.path(), dir.path().join("ciclo")).unwrap();
        std::os::unix::fs::symlink("/nao/existe", dir.path().join("quebrado")).unwrap();
        let entries = list_dir(dir.path()).unwrap();
        assert_eq!(entries.iter().map(|e| e.is_dir).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn finds_the_solutions_of_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        fs::create_dir_all(path("a/b")).unwrap();
        for name in ["a/b/Zero.sln", "Loja.slnx", "a/Outra.sln", "a/Loja.csproj"] {
            fs::write(path(name), "").unwrap();
        }
        let expected = ["Loja.slnx", "a/Outra.sln", "a/b/Zero.sln"].map(path);
        assert_eq!(solutions_in(dir.path()), expected);
    }
}
