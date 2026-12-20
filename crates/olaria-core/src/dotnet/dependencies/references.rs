//! "Gerenciador de Referências": project references across the solution, cycle detection and
//! the edits of the project file.

use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf},
};

use super::from_csproj;
use crate::dotnet::csproj::CsprojEdit;

/// The `ProjectReference`s of each project of the solution.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    edges: HashMap<PathBuf, Vec<PathBuf>>,
}

impl Graph {
    /// Reads the references of every project. A project that cannot be read has none.
    pub fn read(projects: &[PathBuf]) -> Self {
        let edges = projects
            .iter()
            .map(|project| {
                let refs = from_csproj::read(project)
                    .and_then(|deps| deps.frameworks.into_iter().next())
                    .map(|framework| framework.projects.into_iter().map(|p| p.path).collect())
                    .unwrap_or_default();
                (project.clone(), refs)
            })
            .collect();
        Self { edges }
    }

    pub fn from_edges(edges: impl IntoIterator<Item = (PathBuf, Vec<PathBuf>)>) -> Self {
        Self { edges: edges.into_iter().collect() }
    }

    pub fn references(&self, project: &Path) -> &[PathBuf] {
        self.edges.get(project).map_or(&[], Vec::as_slice)
    }

    /// Whether `from` referencing `to` would close a cycle: `to` already reaches `from`.
    pub fn would_cycle(&self, from: &Path, to: &Path) -> bool {
        let mut pending = vec![to.to_path_buf()];
        let mut seen = HashSet::new();
        while let Some(project) = pending.pop() {
            if project == from {
                return true;
            }
            if seen.insert(project.clone()) {
                pending.extend(self.references(&project).iter().cloned());
            }
        }
        false
    }
}

/// `target` relative to the folder `from`, with `\` as MSBuild and Visual Studio write it.
pub fn relative(from: &Path, target: &Path) -> String {
    let from: Vec<Component> = from.components().collect();
    let to: Vec<Component> = target.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".into(); from.len() - common];
    parts.extend(to[common..].iter().map(|part| part.as_os_str().to_string_lossy().into_owned()));
    parts.join("\\")
}

/// What the dialog changes: references to add and to remove, by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReferenceChanges {
    pub add_projects: Vec<PathBuf>,
    pub remove_projects: Vec<PathBuf>,
    pub add_assemblies: Vec<PathBuf>,
}

impl ReferenceChanges {
    pub fn is_empty(&self) -> bool {
        self.add_projects.is_empty()
            && self.remove_projects.is_empty()
            && self.add_assemblies.is_empty()
    }

    /// The edits of `project_file`. Removals use the `Include` text found in the file.
    pub fn edits(&self, project_file: &Path) -> Vec<CsprojEdit> {
        let dir = project_file.parent().unwrap_or(Path::new("/"));
        let existing = from_csproj::read(project_file)
            .and_then(|deps| deps.frameworks.into_iter().next())
            .unwrap_or_default();
        let mut edits = Vec::new();
        for path in &self.remove_projects {
            if let Some(found) = existing.projects.iter().find(|project| project.path == *path) {
                let include = existing_include(project_file, &found.include);
                edits.push(CsprojEdit::RemoveItem { kind: "ProjectReference".into(), include });
            }
        }
        for path in &self.add_projects {
            if !existing.projects.iter().any(|project| project.path == *path) {
                edits.push(CsprojEdit::SetItem {
                    kind: "ProjectReference".into(),
                    include: relative(dir, path),
                    metadata: Vec::new(),
                });
            }
        }
        for path in &self.add_assemblies {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            edits.push(CsprojEdit::SetItem {
                kind: "Reference".into(),
                include: name,
                metadata: vec![("HintPath".into(), relative(dir, path))],
            });
        }
        edits
    }
}

/// The `Include` exactly as in the file (the parsed one has `/` in place of `\`).
fn existing_include(project_file: &Path, normalized: &str) -> String {
    let text = std::fs::read_to_string(project_file).unwrap_or_default();
    let backslashed = normalized.replace('/', "\\");
    if text.contains(&format!("\"{backslashed}\"")) { backslashed } else { normalized.to_owned() }
}

/// The edit that removes a package, a project or an assembly reference by its node.
pub fn remove_edit(kind: &str, include: &str) -> CsprojEdit {
    CsprojEdit::RemoveItem { kind: kind.into(), include: include.into() }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::dotnet::csproj::edit_file;

    fn p(path: &str) -> PathBuf {
        PathBuf::from(path)
    }

    #[test]
    fn finds_cycles_through_the_whole_solution() {
        let graph = Graph::from_edges([
            (p("/s/Api.csproj"), vec![p("/s/Dominio.csproj")]),
            (p("/s/Dominio.csproj"), vec![p("/s/Base.csproj")]),
            (p("/s/Base.csproj"), vec![]),
            (p("/s/Testes.csproj"), vec![p("/s/Api.csproj")]),
        ]);
        assert!(graph.would_cycle(Path::new("/s/Base.csproj"), Path::new("/s/Api.csproj")));
        assert!(graph.would_cycle(Path::new("/s/Api.csproj"), Path::new("/s/Testes.csproj")));
        assert!(!graph.would_cycle(Path::new("/s/Testes.csproj"), Path::new("/s/Base.csproj")));
        assert!(graph.would_cycle(Path::new("/s/Api.csproj"), Path::new("/s/Api.csproj")));
    }

    #[test]
    fn relative_paths_use_backslash_like_visual_studio() {
        assert_eq!(
            relative(Path::new("/s/Api"), Path::new("/s/Dominio/Dominio.csproj")),
            "..\\Dominio\\Dominio.csproj"
        );
        assert_eq!(
            relative(Path::new("/s/Api"), Path::new("/s/Api/libs/Lib.dll")),
            "libs\\Lib.dll"
        );
    }

    #[test]
    fn applies_adds_and_removes_in_one_write_keeping_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let api = dir.path().join("Api/Api.csproj");
        fs::create_dir_all(api.parent().unwrap()).unwrap();
        let original = "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <!-- nota -->\n  <ItemGroup>\n    <ProjectReference Include=\"..\\Velho\\Velho.csproj\" />\n    <ProjectReference Include=\"..\\Base\\Base.csproj\" />\n  </ItemGroup>\n</Project>\n";
        fs::write(&api, original).unwrap();
        let changes = ReferenceChanges {
            add_projects: vec![dir.path().join("Dominio/Dominio.csproj")],
            remove_projects: vec![dir.path().join("Velho/Velho.csproj")],
            add_assemblies: vec![dir.path().join("Api/libs/Lib.dll")],
        };
        edit_file(&api, &changes.edits(&api)).unwrap();
        let text = fs::read_to_string(&api).unwrap();
        assert!(text.contains("<!-- nota -->"));
        assert!(!text.contains("Velho"));
        assert!(text.contains("<ProjectReference Include=\"..\\Base\\Base.csproj\" />"));
        assert!(
            text.contains("<ProjectReference Include=\"..\\Dominio\\Dominio.csproj\" />"),
            "{text}"
        );
        assert!(
            text.contains("<Reference Include=\"Lib\" HintPath=\"libs\\Lib.dll\" />"),
            "{text}"
        );
    }
}
