//! A batch of package changes in the solution, applied all or nothing: every file is written,
//! then `dotnet restore` runs, and if it fails every file goes back to what it was.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use roxmltree::Document;

use super::central::{self, CentralPackages};
use crate::{
    dotnet::csproj::{CsprojEdit, apply},
    support::fs::write_atomic,
};

/// One package in one project: `from` → `to`; `None` means absent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageChange {
    pub project: PathBuf,
    pub id: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

impl PackageChange {
    /// "Loja.Api · Serilog 4.0.0 → 4.1.0", for the preview.
    pub fn describe(&self) -> String {
        let project = self.project.file_stem().unwrap_or_default().to_string_lossy();
        let what = match (&self.from, &self.to) {
            (Some(from), Some(to)) => format!("{from} → {to}"),
            (None, Some(to)) => format!("instalar {to}"),
            (Some(from), None) => format!("desinstalar {from}"),
            (None, None) => String::new(),
        };
        format!("{project} · {} {what}", self.id)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    #[error("Não foi possível ler ou gravar {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("Não foi possível alterar {}: {message}", path.display())]
    Edit { path: PathBuf, message: String },
    #[error("A restauração falhou; nenhum arquivo foi alterado.\n{0}")]
    Restore(String),
}

/// Sets the version of an existing `PackageReference` without touching its other attributes, or
/// adds one. `version` `None` writes it without a version (central management).
fn set_reference(text: &str, id: &str, version: Option<&str>) -> Result<String, String> {
    let document = Document::parse(text).map_err(|e| e.to_string())?;
    let found = document.root_element().descendants().find(|e| {
        e.tag_name().name() == "PackageReference"
            && e.attribute("Include").is_some_and(|i| i.eq_ignore_ascii_case(id))
    });
    let splice = |range: std::ops::Range<usize>, with: &str| {
        format!("{}{with}{}", &text[..range.start], &text[range.end..])
    };
    match (found, version) {
        (Some(found), Some(version)) => match found.attribute_node("Version") {
            Some(attribute) => Ok(splice(attribute.range_value(), version)),
            None => {
                let at = found.range().start + "<PackageReference".len();
                Ok(splice(at..at, &format!(" Version=\"{version}\"")))
            }
        },
        (Some(_), None) => Ok(text.to_owned()),
        (None, version) => {
            let metadata = version.map(|v| vec![("Version".to_owned(), v.to_owned())]);
            let edit = CsprojEdit::SetItem {
                kind: "PackageReference".into(),
                include: id.to_owned(),
                metadata: metadata.unwrap_or_default(),
            };
            apply(text, &[edit]).map_err(|e| e.to_string())
        }
    }
}

type Files = BTreeMap<PathBuf, (String, String)>;

/// The current text of `path` in the batch: what an earlier change left, or the file's.
fn text_of(files: &mut Files, path: &Path) -> Result<String, PlanError> {
    if let Some((_, now)) = files.get(path) {
        return Ok(now.clone());
    }
    let text = fs::read_to_string(path)
        .map_err(|source| PlanError::Io { path: path.to_path_buf(), source })?;
    files.insert(path.to_path_buf(), (text.clone(), text.clone()));
    Ok(text)
}

fn set_text(files: &mut Files, path: &Path, text: String) {
    if let Some((_, now)) = files.get_mut(path) {
        *now = text;
    }
}

/// The new text of each file the changes touch, in memory: path → (before, after).
pub fn plan(
    changes: &[PackageChange],
    central: Option<&CentralPackages>,
) -> Result<Files, PlanError> {
    let mut files = Files::new();
    for change in changes {
        let edit_error =
            |path: &Path, message: String| PlanError::Edit { path: path.to_path_buf(), message };
        let project = text_of(&mut files, &change.project)?;
        let (bom, body) =
            project.strip_prefix('\u{feff}').map_or(("", project.as_str()), |b| ("\u{feff}", b));
        let changed = match (&change.to, central) {
            (None, _) => {
                let edit = CsprojEdit::RemoveItem {
                    kind: "PackageReference".into(),
                    include: change.id.clone(),
                };
                apply(body, &[edit]).map_err(|e| edit_error(&change.project, e.to_string()))?
            }
            (Some(version), Some(central)) => {
                let props = text_of(&mut files, &central.file)?;
                let props = central::set_version(&props, &change.id, version)
                    .map_err(|e| edit_error(&central.file, e.to_string()))?;
                set_text(&mut files, &central.file, props);
                set_reference(body, &change.id, None).map_err(|e| edit_error(&change.project, e))?
            }
            (Some(version), None) => set_reference(body, &change.id, Some(version))
                .map_err(|e| edit_error(&change.project, e))?,
        };
        set_text(&mut files, &change.project, format!("{bom}{changed}"));
    }
    files.retain(|_, (before, after)| before != after);
    Ok(files)
}

/// Writes the files and runs `restore`; when it fails, the files go back as they were.
pub fn apply_all(
    files: &Files,
    restore: impl FnOnce() -> Result<(), String>,
) -> Result<(), PlanError> {
    let mut written: Vec<&Path> = Vec::new();
    let undo = |written: &[&Path]| {
        for path in written {
            match files.get(*path) {
                // A file the batch created goes away.
                Some((before, _)) if before.is_empty() => _ = fs::remove_file(path),
                Some((before, _)) => _ = write_atomic(path, before.as_bytes()),
                None => {}
            }
        }
    };
    for (path, (_, after)) in files {
        if let Err(source) = write_atomic(path, after.as_bytes()) {
            undo(&written);
            return Err(PlanError::Io { path: path.clone(), source });
        }
        written.push(path);
    }
    restore().map_err(|output| {
        undo(&written);
        PlanError::Restore(output)
    })
}

/// Files of "Converter para gerenciamento central": a new `Directory.Packages.props` beside the
/// solution with the highest version of each package, and the projects without `Version`.
pub fn convert_to_central(solution_dir: &Path, projects: &[PathBuf]) -> Result<Files, PlanError> {
    let mut files = Files::new();
    let mut versions: BTreeMap<String, String> = BTreeMap::new();
    for project in projects {
        let text = fs::read_to_string(project)
            .map_err(|source| PlanError::Io { path: project.clone(), source })?;
        let (stripped, removed) = central::strip_versions(&text)
            .map_err(|e| PlanError::Edit { path: project.clone(), message: e.to_string() })?;
        for (id, version) in removed {
            let known = versions
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&id))
                .map(|(k, v)| (k.clone(), v.clone()));
            match known {
                Some((key, old)) if super::solution::compare(&old, &version).is_lt() => {
                    versions.insert(key, version);
                }
                Some(_) => {}
                None => {
                    versions.insert(id, version);
                }
            }
        }
        if stripped != text {
            files.insert(project.clone(), (text, stripped));
        }
    }
    let props = solution_dir.join(central::FILE);
    files.insert(props, (String::new(), central::new_file(&versions)));
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    const API: &str = "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <ItemGroup>\n    <PackageReference Include=\"Serilog\" Version=\"4.0.0\" PrivateAssets=\"all\" />\n  </ItemGroup>\n</Project>\n";

    fn change(project: &Path, id: &str, from: Option<&str>, to: Option<&str>) -> PackageChange {
        PackageChange {
            project: project.into(),
            id: id.into(),
            from: from.map(Into::into),
            to: to.map(Into::into),
        }
    }

    #[test]
    fn updates_keep_other_attributes_and_a_failed_restore_undoes_everything() {
        let dir = tempfile::tempdir().unwrap();
        let (api, lib) = (dir.path().join("Api.csproj"), dir.path().join("Lib.csproj"));
        fs::write(&api, API).unwrap();
        fs::write(&lib, "\u{feff}<Project Sdk=\"Microsoft.NET.Sdk\">\n</Project>\n").unwrap();
        let changes = [
            change(&api, "Serilog", Some("4.0.0"), Some("4.1.0")),
            change(&lib, "Serilog", None, Some("4.1.0")),
        ];
        let files = plan(&changes, None).unwrap();
        assert_eq!(files.len(), 2);
        assert!(
            files[&api].1.contains("Include=\"Serilog\" Version=\"4.1.0\" PrivateAssets=\"all\"")
        );
        assert!(files[&lib].1.starts_with('\u{feff}'));
        assert!(
            files[&lib].1.contains("<PackageReference Include=\"Serilog\" Version=\"4.1.0\" />")
        );

        let failed = apply_all(&files, || Err("NU1101: pacote não encontrado".into()));
        assert!(matches!(failed, Err(PlanError::Restore(output)) if output.contains("NU1101")));
        assert_eq!(fs::read_to_string(&api).unwrap(), API);
        apply_all(&files, || Ok(())).unwrap();
        assert!(fs::read_to_string(&api).unwrap().contains("4.1.0"));
        assert_eq!(changes[0].describe(), "Api · Serilog 4.0.0 → 4.1.0");
    }

    #[test]
    fn central_management_writes_the_props_and_no_version_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let api = dir.path().join("Api.csproj");
        fs::write(&api, "<Project Sdk=\"Microsoft.NET.Sdk\">\n</Project>\n").unwrap();
        let files = convert_to_central(dir.path(), std::slice::from_ref(&api)).unwrap();
        apply_all(&files, || Ok(())).unwrap();
        let central = CentralPackages::find(dir.path()).unwrap();
        let files = plan(&[change(&api, "Serilog", None, Some("4.1.0"))], Some(&central)).unwrap();
        apply_all(&files, || Ok(())).unwrap();
        assert!(
            fs::read_to_string(&api).unwrap().contains("<PackageReference Include=\"Serilog\" />")
        );
        let central = CentralPackages::find(dir.path()).unwrap();
        assert_eq!(central.version_of("serilog"), Some("4.1.0"));

        fs::write(&api, API.replace("4.0.0", "3.0.0")).unwrap();
        let files = convert_to_central(dir.path(), std::slice::from_ref(&api)).unwrap();
        let props = &files[&dir.path().join(central::FILE)].1;
        assert!(props.contains("Include=\"Serilog\" Version=\"3.0.0\""));
        assert!(
            files[&api]
                .1
                .contains("<PackageReference Include=\"Serilog\" PrivateAssets=\"all\" />")
        );
    }
}
