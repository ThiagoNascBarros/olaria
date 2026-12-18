//! Changes to the solution file: solution folders, renaming, and later projects.
//!
//! Only the lines that change are touched: the rest of the file stays byte for byte.

use std::{
    collections::hash_map::RandomState,
    fs,
    hash::{BuildHasher, Hasher},
    io,
    path::{Path, PathBuf},
};

use thiserror::Error;

use crate::{
    dotnet::solution::{Solution, SolutionError, SolutionItem},
    files::{FileNameError, validate_file_name},
    support::fs::write_atomic,
};

/// GUID the `.sln` format uses to mark a solution folder.
const SOLUTION_FOLDER: &str = "2150E333-8FDC-42A3-9474-1A3956D46DE8";

#[derive(Debug, Error)]
pub enum SolutionEditError {
    #[error(transparent)]
    Name(#[from] FileNameError),
    #[error("Já existe a pasta de solução {0} aqui.")]
    Exists(String),
    #[error("A pasta de solução {0} não existe.")]
    MissingParent(String),
    #[error("O nome {0} tem aspas, que o arquivo .sln não aceita.")]
    Quote(String),
    #[error("Só arquivos .sln e .slnx têm pastas de solução.")]
    Unsupported,
    #[error("Já existe {0} aqui.")]
    FileExists(String),
    #[error(transparent)]
    Solution(#[from] SolutionError),
    #[error("Não foi possível gravar {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
}

/// Adds a solution folder inside `parent` (names from the root; empty for the root).
pub fn add_solution_folder(
    solution_file: &Path,
    parent: &[String],
    name: &str,
) -> Result<(), SolutionEditError> {
    validate_file_name(name)?;
    let solution = Solution::open(solution_file)?;
    let siblings = folder_items(&solution.items, parent)
        .ok_or_else(|| SolutionEditError::MissingParent(parent.join("/")))?;
    let taken = siblings.iter().any(|item| match item {
        SolutionItem::Folder { name: existing, .. } => existing.eq_ignore_ascii_case(name),
        SolutionItem::Project(project) => project.name.eq_ignore_ascii_case(name),
    });
    if taken {
        return Err(SolutionEditError::Exists(name.to_owned()));
    }
    let io = |source| SolutionEditError::Io { path: solution_file.to_path_buf(), source };
    let bytes = fs::read(solution_file).map_err(io)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let extension = solution_file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let changed = match extension.as_str() {
        "slnx" => slnx_add_folder(&text, parent, name),
        "sln" if name.contains('"') => return Err(SolutionEditError::Quote(name.to_owned())),
        "sln" => sln_add_folder(&text, parent, name, &new_guid())?,
        _ => return Err(SolutionEditError::Unsupported),
    };
    write_atomic(solution_file, changed.as_bytes()).map_err(io)
}

/// Items inside the folder at `path`, or the root items for an empty path.
fn folder_items<'a>(items: &'a [SolutionItem], path: &[String]) -> Option<&'a [SolutionItem]> {
    let Some((first, rest)) = path.split_first() else { return Some(items) };
    items.iter().find_map(|item| match item {
        SolutionItem::Folder { name, items } if name == first => folder_items(items, rest),
        _ => None,
    })
}

fn newline_of(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// `<Folder Name="/pai/nome/" />` right before `</Solution>`, indented like its siblings.
fn slnx_add_folder(text: &str, parent: &[String], name: &str) -> String {
    let newline = newline_of(text);
    let full = parent.iter().map(String::as_str).chain([name]).collect::<Vec<_>>().join("/");
    let indent = text
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .find(|line| {
            let body = line.trim_start();
            body.starts_with('<')
                && !body.starts_with("<Solution")
                && !body.starts_with("</")
                && !body.starts_with("<?")
        })
        .map(|line| &line[..line.len() - line.trim_start().len()])
        .unwrap_or("  ");
    let line = format!("{indent}<Folder Name=\"/{}/\" />", xml_escape(&full));
    match text.rfind("</Solution>") {
        Some(end) => {
            // The closing tag keeps its own line and indentation.
            let line_start = text[..end].rfind('\n').map_or(0, |index| index + 1);
            let before_tag = &text[line_start..end];
            if before_tag.trim().is_empty() {
                format!("{}{line}{newline}{}", &text[..line_start], &text[line_start..])
            } else {
                format!("{}{newline}{line}{newline}{}", &text[..end], &text[end..])
            }
        }
        None => format!("{text}{newline}{line}{newline}"),
    }
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The folder's `Project(...)` entry before `Global`, and its parent in `NestedProjects`.
fn sln_add_folder(
    text: &str,
    parent: &[String],
    name: &str,
    id: &str,
) -> Result<String, SolutionEditError> {
    let newline = newline_of(text);
    let parent_id = match parent.is_empty() {
        true => None,
        false => Some(
            sln_folder_id(text, parent)
                .ok_or_else(|| SolutionEditError::MissingParent(parent.join("/")))?,
        ),
    };
    let entry = format!(
        "Project(\"{{{SOLUTION_FOLDER}}}\") = \"{name}\", \"{name}\", \"{{{id}}}\"{newline}EndProject{newline}"
    );
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
    let global = lines.iter().position(|line| line.trim() == "Global").unwrap_or(lines.len());
    lines.insert(global, entry);
    if let Some(parent_id) = parent_id {
        let nested = format!("\t\t{{{id}}} = {{{parent_id}}}{newline}");
        let section =
            lines.iter().position(|line| line.trim().starts_with("GlobalSection(NestedProjects)"));
        match section {
            Some(start) => {
                let end = (start..lines.len())
                    .find(|&index| lines[index].trim() == "EndGlobalSection")
                    .unwrap_or(lines.len());
                lines.insert(end, nested);
            }
            None => {
                let end = lines
                    .iter()
                    .rposition(|line| line.trim() == "EndGlobal")
                    .unwrap_or(lines.len());
                let block = format!(
                    "\tGlobalSection(NestedProjects) = preSolution{newline}{nested}\tEndGlobalSection{newline}"
                );
                lines.insert(end, block);
            }
        }
    }
    Ok(lines.concat())
}

/// GUID of the solution folder at `path`, following `NestedProjects` from the root.
fn sln_folder_id(text: &str, path: &[String]) -> Option<String> {
    let mut folders = Vec::new();
    let mut parents = std::collections::HashMap::new();
    let mut in_nested = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with("Project(") {
            let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
            if let [kind, name, _, id, ..] = quoted[..]
                && guid(kind) == SOLUTION_FOLDER
            {
                folders.push((guid(id), name.to_owned()));
            }
        } else if line.starts_with("GlobalSection(NestedProjects)") {
            in_nested = true;
        } else if line.starts_with("EndGlobalSection") {
            in_nested = false;
        } else if in_nested && let Some((child, parent)) = line.split_once('=') {
            parents.insert(guid(child), guid(parent));
        }
    }
    let mut current: Option<String> = None;
    for name in path {
        let found = folders
            .iter()
            .find(|(id, folder)| folder == name && parents.get(id) == current.as_ref())?;
        current = Some(found.0.clone());
    }
    current
}

fn guid(text: &str) -> String {
    text.trim().trim_matches(['{', '}']).to_uppercase()
}

/// A new random GUID, in the upper case form the `.sln` uses, without a new dependency.
pub(crate) fn new_guid() -> String {
    let half = || {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.as_nanos()),
        );
        hasher.finish()
    };
    let bits = (u128::from(half()) << 64) | u128::from(half());
    // Version 4 and the RFC 4122 variant, like any GUID that Visual Studio makes.
    let bits = (bits & !(0xF << 76) | (0x4 << 76)) & !(0x3 << 62) | (0x2 << 62);
    let hex = format!("{bits:032X}");
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// Renames the solution file, keeping its extension: `Mercado` or `Mercado.slnx` both give
/// `Mercado.slnx`. The projects are referenced by relative paths, so nothing inside changes.
pub fn rename_solution(file: &Path, new_name: &str) -> Result<PathBuf, SolutionEditError> {
    let extension = file.extension().and_then(std::ffi::OsStr::to_str).unwrap_or_default();
    let suffix = format!(".{extension}");
    let stem = new_name.trim();
    let cut = stem.len().checked_sub(suffix.len()).filter(|&cut| cut > 0);
    let stem = cut
        .filter(|&cut| stem.get(cut..).is_some_and(|end| end.eq_ignore_ascii_case(&suffix)))
        .map_or(stem, |cut| &stem[..cut]);
    let name = format!("{stem}{suffix}");
    validate_file_name(stem)?;
    let target = file.with_file_name(&name);
    if target == file {
        return Ok(target);
    }
    if fs::symlink_metadata(&target).is_ok() {
        return Err(SolutionEditError::FileExists(name));
    }
    let io = |source| SolutionEditError::Io { path: file.to_path_buf(), source };
    fs::rename(file, &target).map_err(io)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_solution_keeps_the_extension() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Loja.slnx");
        fs::write(&file, "<Solution />").unwrap();
        let renamed = rename_solution(&file, "Mercado").unwrap();
        assert_eq!(renamed, dir.path().join("Mercado.slnx"));
        assert!(!file.exists());
        assert_eq!(fs::read_to_string(&renamed).unwrap(), "<Solution />");
        let again = rename_solution(&renamed, "Feira.slnx").unwrap();
        assert_eq!(again, dir.path().join("Feira.slnx"));
        fs::write(dir.path().join("Outra.slnx"), "").unwrap();
        let taken = rename_solution(&again, "Outra").unwrap_err();
        assert_eq!(taken.to_string(), "Já existe Outra.slnx aqui.");
        assert!(rename_solution(&again, "a/b").is_err());
        assert!(again.exists());
    }

    fn names(items: &[SolutionItem]) -> Vec<String> {
        let mut found = Vec::new();
        for item in items {
            match item {
                SolutionItem::Folder { name, items } => {
                    found.push(format!("{name}/"));
                    found.extend(names(items).into_iter().map(|child| format!("{name}/{child}")));
                }
                SolutionItem::Project(project) => found.push(project.name.clone()),
            }
        }
        found
    }

    #[test]
    fn slnx_gets_one_new_line_and_nothing_else_changes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Loja.slnx");
        let before = "<Solution>\n    <Folder Name=\"/src/\">\n        <Project Path=\"src/A/A.csproj\" />\n    </Folder>\n</Solution>\n";
        fs::write(&file, before).unwrap();

        add_solution_folder(&file, &["src".into()], "Testes").unwrap();

        let after = fs::read_to_string(&file).unwrap();
        let mut expected: Vec<&str> = before.lines().collect();
        expected.insert(4, "    <Folder Name=\"/src/Testes/\" />");
        assert_eq!(after.lines().collect::<Vec<_>>(), expected);
        let solution = Solution::open(&file).unwrap();
        assert_eq!(names(&solution.items), ["src/", "src/Testes/", "src/A"]);
    }

    #[test]
    fn slnx_with_the_whole_solution_on_one_line() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Loja.slnx");
        fs::write(&file, "<Solution><Project Path=\"A/A.csproj\" /></Solution>").unwrap();
        add_solution_folder(&file, &[], "Docs").unwrap();
        let solution = Solution::open(&file).unwrap();
        assert_eq!(names(&solution.items), ["Docs/", "A"]);
    }

    const SLN: &str = "\r\nMicrosoft Visual Studio Solution File, Format Version 12.00\r\n\
Project(\"{FAE04EC0-301F-11D3-BF4B-00C04F79EFBC}\") = \"A\", \"A\\A.csproj\", \"{11111111-1111-1111-1111-111111111111}\"\r\n\
EndProject\r\n\
Project(\"{2150E333-8FDC-42A3-9474-1A3956D46DE8}\") = \"src\", \"src\", \"{22222222-2222-2222-2222-222222222222}\"\r\n\
EndProject\r\n\
Global\r\n\
\tGlobalSection(SolutionProperties) = preSolution\r\n\
\t\tHideSolutionNode = FALSE\r\n\
\tEndGlobalSection\r\n\
EndGlobal\r\n";

    #[test]
    fn sln_gets_the_entry_and_the_nesting() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Loja.sln");
        fs::write(&file, SLN).unwrap();

        add_solution_folder(&file, &["src".into()], "Testes").unwrap();
        add_solution_folder(&file, &[], "Docs").unwrap();

        let after = fs::read_to_string(&file).unwrap();
        assert!(after.contains(
            "Project(\"{2150E333-8FDC-42A3-9474-1A3956D46DE8}\") = \"Testes\", \"Testes\", \"{"
        ));
        assert!(after.contains("\tGlobalSection(NestedProjects) = preSolution\r\n\t\t{"));
        assert!(!after.replace("\r\n", "").contains('\n'), "mantém CRLF");
        assert!(after.starts_with(&SLN[..SLN.find("Global\r\n").unwrap()]));
        let solution = Solution::open(&file).unwrap();
        assert_eq!(names(&solution.items), ["Docs/", "src/", "src/Testes/", "A"]);
    }

    #[test]
    fn sln_refuses_a_quote_in_the_name_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Loja.sln");
        fs::write(&file, SLN).unwrap();

        let error = add_solution_folder(&file, &[], "Docs \"antigos\"").unwrap_err();
        assert!(matches!(error, SolutionEditError::Quote(_)));
        assert_eq!(fs::read_to_string(&file).unwrap(), SLN);
    }

    #[test]
    fn same_name_on_the_same_level_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Loja.sln");
        fs::write(&file, SLN).unwrap();
        let error = add_solution_folder(&file, &[], "SRC").unwrap_err();
        assert_eq!(error.to_string(), "Já existe a pasta de solução SRC aqui.");
        assert_eq!(fs::read_to_string(&file).unwrap(), SLN);
        let missing = add_solution_folder(&file, &["nada".into()], "x").unwrap_err();
        assert_eq!(missing.to_string(), "A pasta de solução nada não existe.");
    }

    #[test]
    fn guids_are_new_and_well_formed() {
        let (a, b) = (new_guid(), new_guid());
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(&a[14..15], "4");
        assert!(a.chars().all(|c| c == '-' || c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
    }
}
