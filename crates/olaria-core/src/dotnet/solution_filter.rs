//! Solution filters (`.slnf`): a solution with only some of its projects loaded.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::json;

use super::solution::normalize;
use crate::support::fs::write_atomic;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolutionFilter {
    /// The `.slnf` itself.
    pub path: PathBuf,
    /// The `.sln` or `.slnx` it filters.
    pub solution: PathBuf,
    /// The projects it keeps loaded, absolute.
    pub projects: Vec<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum FilterError {
    #[error("Não foi possível ler {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("{} não é um filtro de solução válido: {message}", path.display())]
    Invalid { path: PathBuf, message: String },
    #[error("Não foi possível gravar {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
}

/// `a\b` or `a/b`, relative to `base`, made absolute.
fn absolute(base: &Path, relative: &str) -> PathBuf {
    normalize(&base.join(relative.replace('\\', "/")))
}

/// `target` relative to `base`, with `\` as Visual Studio writes it.
fn relative(base: &Path, target: &Path) -> String {
    super::dependencies::references::relative(base, target)
}

impl SolutionFilter {
    pub fn read(path: &Path) -> Result<Self, FilterError> {
        let text = fs::read_to_string(path)
            .map_err(|source| FilterError::Read { path: path.to_path_buf(), source })?;
        let invalid = |message: &str| FilterError::Invalid {
            path: path.to_path_buf(),
            message: message.into(),
        };
        let json: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|error| invalid(&error.to_string()))?;
        let solution =
            json["solution"]["path"].as_str().ok_or_else(|| invalid("falta solution.path"))?;
        let dir = path.parent().unwrap_or(Path::new("/"));
        let solution = absolute(dir, solution);
        let base = solution.parent().unwrap_or(Path::new("/")).to_path_buf();
        let projects = json["solution"]["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|project| project.as_str())
            .map(|project| absolute(&base, project))
            .collect();
        Ok(Self { path: path.to_path_buf(), solution, projects })
    }

    /// Writes the file in the format Visual Studio writes, paths with `\`.
    pub fn write(&self) -> Result<(), FilterError> {
        let dir = self.path.parent().unwrap_or(Path::new("/"));
        let base = self.solution.parent().unwrap_or(Path::new("/"));
        let projects: Vec<String> =
            self.projects.iter().map(|project| relative(base, project)).collect();
        let json = json!({
            "solution": { "path": relative(dir, &self.solution), "projects": projects }
        });
        let mut text = serde_json::to_string_pretty(&json).unwrap_or_default();
        text.push('\n');
        write_atomic(&self.path, text.as_bytes())
            .map_err(|source| FilterError::Write { path: self.path.clone(), source })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_as_visual_studio() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Api.slnf");
        let text = r#"{
  "solution": {
    "path": "Loja.slnx",
    "projects": [
      "src\\Loja.Api\\Loja.Api.csproj",
      "src/Loja.Dominio/Loja.Dominio.csproj"
    ]
  }
}"#;
        fs::write(&file, text).unwrap();
        let filter = SolutionFilter::read(&file).unwrap();
        assert_eq!(filter.solution, dir.path().join("Loja.slnx"));
        assert_eq!(
            filter.projects,
            [
                dir.path().join("src/Loja.Api/Loja.Api.csproj"),
                dir.path().join("src/Loja.Dominio/Loja.Dominio.csproj")
            ]
        );
        let copy = SolutionFilter { path: dir.path().join("Copia.slnf"), ..filter.clone() };
        copy.write().unwrap();
        let written = fs::read_to_string(&copy.path).unwrap();
        assert!(written.contains(r#""src\\Loja.Dominio\\Loja.Dominio.csproj""#), "{written}");
        assert_eq!(SolutionFilter::read(&copy.path).unwrap().projects, filter.projects);
    }
}
