//! Adding projects to a solution and removing them, through `dotnet sln`.

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use super::{
    Dotnet, DotnetError,
    project::{CreateError, NewProject, validate_name},
    solution::{Solution, SolutionError, normalize},
};
use crate::support::fs::write_atomic;

#[derive(Debug, thiserror::Error)]
pub enum ProjectEditError {
    #[error("{} já faz parte da solução.", name_of(.0))]
    AlreadyInSolution(PathBuf),
    #[error("{} não faz parte da solução.", name_of(.0))]
    NotInSolution(PathBuf),
    #[error(transparent)]
    Solution(#[from] SolutionError),
    #[error(transparent)]
    Dotnet(#[from] DotnetError),
    #[error(transparent)]
    Create(#[from] CreateError),
    #[error("Não foi possível gravar {}: {source}", path.display())]
    Io { path: PathBuf, source: std::io::Error },
}

fn name_of(path: &Path) -> String {
    path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

fn listed(solution_file: &Path, csproj: &Path) -> Result<bool, SolutionError> {
    let solution = Solution::open(solution_file)?;
    let csproj = normalize(csproj);
    Ok(solution.projects().iter().any(|project| project.file == csproj))
}

/// `dotnet sln <solução> add <projeto>`, in `folder` (names from the root, `Fontes/Testes`) or at
/// the root. Refuses a project that is already there.
pub fn add_project(
    dotnet: &Dotnet,
    solution_file: &Path,
    csproj: &Path,
    folder: Option<&str>,
    on_line: &(dyn Fn(String) + Sync),
) -> Result<(), ProjectEditError> {
    if listed(solution_file, csproj)? {
        return Err(ProjectEditError::AlreadyInSolution(csproj.to_path_buf()));
    }
    let cwd = solution_file.parent().unwrap_or(Path::new("/"));
    let mut arguments: Vec<OsString> = vec!["sln".into(), solution_file.into(), "add".into()];
    arguments.push(csproj.into());
    match folder.filter(|folder| !folder.is_empty()) {
        Some(folder) => arguments.extend(["--solution-folder".into(), folder.into()]),
        // Otherwise `dotnet` makes solution folders out of the project's own folders.
        None => arguments.push("--in-root".into()),
    }
    dotnet.run(&arguments, cwd, on_line)?;
    Ok(())
}

/// `dotnet sln <solução> remove <projeto>`. The project's files stay on disk. If `dotnet`
/// refuses (a project that no longer exists, for example), the entry is taken out of the file
/// directly.
pub fn remove_project(
    dotnet: &Dotnet,
    solution_file: &Path,
    csproj: &Path,
    on_line: &(dyn Fn(String) + Sync),
) -> Result<(), ProjectEditError> {
    if !listed(solution_file, csproj)? {
        return Err(ProjectEditError::NotInSolution(csproj.to_path_buf()));
    }
    let cwd = solution_file.parent().unwrap_or(Path::new("/"));
    let arguments: Vec<OsString> =
        vec!["sln".into(), solution_file.into(), "remove".into(), csproj.into()];
    let ran = dotnet.run(&arguments, cwd, on_line);
    if !listed(solution_file, csproj)? {
        return Ok(());
    }
    if let Err(error @ DotnetError::Cancelled) = ran {
        return Err(error.into());
    }
    remove_entry(solution_file, csproj)
}

/// Takes the project out of a `.slnx` (its `<Project>` element) or a `.sln` (its block and the
/// lines with its GUID).
fn remove_entry(solution_file: &Path, csproj: &Path) -> Result<(), ProjectEditError> {
    let io = |source| ProjectEditError::Io { path: solution_file.to_path_buf(), source };
    let text = fs::read_to_string(solution_file).map_err(io)?;
    let root = solution_file.parent().unwrap_or(Path::new("/"));
    let csproj = normalize(csproj);
    let points_to_it =
        |relative: &str| normalize(&root.join(relative.replace('\\', "/"))) == csproj;
    let is_slnx = solution_file.extension().is_some_and(|extension| extension == "slnx");
    let kept = match is_slnx {
        true => remove_from_slnx(&text, points_to_it),
        false => remove_from_sln(&text, points_to_it),
    };
    write_atomic(solution_file, kept.as_bytes()).map_err(io)
}

fn remove_from_slnx(text: &str, points_to_it: impl Fn(&str) -> bool) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut skipping = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if skipping {
            skipping = !trimmed.starts_with("</Project>");
            continue;
        }
        let path = trimmed
            .strip_prefix("<Project Path=\"")
            .and_then(|rest| rest.split('"').next())
            .filter(|path| points_to_it(path));
        if path.is_some() {
            // `<Project ... />` ends here; `<Project ...>` goes until `</Project>`.
            skipping = !trimmed.trim_end().ends_with("/>");
            continue;
        }
        kept.push_str(line);
    }
    kept
}

fn remove_from_sln(text: &str, points_to_it: impl Fn(&str) -> bool) -> String {
    // Project("{tipo}") = "Nome", "Caminho\Nome.csproj", "{GUID}"
    let guid = text.lines().find_map(|line| {
        let fields: Vec<&str> = line.strip_prefix("Project(")?.split('"').collect();
        let (path, guid) = (fields.get(5)?, fields.get(7)?);
        points_to_it(path).then(|| guid.to_uppercase())
    });
    let Some(guid) = guid else { return text.to_owned() };
    let mut kept = String::with_capacity(text.len());
    let mut skipping = false;
    for line in text.split_inclusive('\n') {
        if skipping {
            skipping = line.trim() != "EndProject";
            continue;
        }
        if line.starts_with("Project(") && line.to_uppercase().contains(&guid) {
            skipping = true;
            continue;
        }
        if line.to_uppercase().contains(&guid) {
            continue;
        }
        kept.push_str(line);
    }
    kept
}

impl NewProject {
    /// Creates only the project, in `<pasta da solução>/<Nome>`, and adds it to the solution. If
    /// adding fails, the new folder is deleted: nothing is left halfway.
    pub fn create_in_solution(
        &self,
        dotnet: &Dotnet,
        solution_file: &Path,
        folder: Option<&str>,
        on_line: &(dyn Fn(String) + Sync),
    ) -> Result<PathBuf, ProjectEditError> {
        validate_name(&self.name).map_err(CreateError::from)?;
        let root = solution_file.parent().unwrap_or(Path::new("/"));
        let project_dir = root.join(&self.name);
        if fs::symlink_metadata(&project_dir).is_ok() {
            return Err(CreateError::AlreadyExists(project_dir).into());
        }
        let framework = dotnet.sdk_version(root)?.framework();
        let io = |path: &Path| {
            let path = path.to_path_buf();
            move |source| ProjectEditError::Io { path, source }
        };
        let staging =
            tempfile::Builder::new().prefix(".olaria-").tempdir_in(root).map_err(io(root))?;
        let new_project = self.template.args(&self.name, &self.name, Some(&framework));
        dotnet.run(&new_project, staging.path(), on_line)?;
        // Some templates create a second project next to the main one (Blazor `.Client`).
        let extra = extra_projects(staging.path(), &self.name);
        for name in std::iter::once(&self.name).chain(&extra) {
            let target = root.join(name);
            if fs::symlink_metadata(&target).is_ok() {
                return Err(CreateError::AlreadyExists(target).into());
            }
        }
        let mut moved = Vec::new();
        for name in std::iter::once(&self.name).chain(&extra) {
            let target = root.join(name);
            if let Err(source) = fs::rename(staging.path().join(name), &target) {
                moved.iter().for_each(|dir: &PathBuf| drop(fs::remove_dir_all(dir)));
                return Err(ProjectEditError::Io { path: target, source });
            }
            moved.push(target);
        }
        let extension = self.template.project_extension();
        let csproj = project_dir.join(format!("{}.{extension}", self.name));
        let mut projects = vec![csproj.clone()];
        for name in &extra {
            projects.extend(project_in(&root.join(name)));
        }
        for project in &projects {
            if let Err(error) = add_project(dotnet, solution_file, project, folder, on_line) {
                moved.iter().for_each(|dir| drop(fs::remove_dir_all(dir)));
                return Err(error);
            }
        }
        Ok(csproj)
    }
}

/// Folders other than `main` that `dotnet new` created with a project file inside.
fn extra_projects(staging: &Path, main: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(staging) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir() && project_in(&entry.path()).is_some())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name != main)
        .collect();
    names.sort();
    names
}

fn project_in(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.filter_map(Result::ok).map(|entry| entry.path()).find(|path| {
        path.extension()
            .is_some_and(|ext| matches!(ext.to_str(), Some("csproj" | "fsproj" | "vbproj")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_a_project_from_a_slnx_by_hand() {
        let text = "<Solution>\n  <Folder Name=\"/Fontes/\">\n    <Project Path=\"Loja.Api/Loja.Api.csproj\" />\n  </Folder>\n  <Project Path=\"Velho/Velho.csproj\">\n    <BuildType Project=\"Debug\" />\n  </Project>\n  <Project Path=\"Loja.Cli/Loja.Cli.csproj\" />\n</Solution>\n";
        let points = |name: &'static str| move |path: &str| path == name;
        let kept = remove_from_slnx(text, points("Velho/Velho.csproj"));
        assert!(!kept.contains("Velho") && !kept.contains("BuildType"), "{kept}");
        assert!(kept.contains("Loja.Cli") && kept.contains("Loja.Api"));
        let kept = remove_from_slnx(&kept, points("Loja.Api/Loja.Api.csproj"));
        assert!(kept.contains("<Folder Name=\"/Fontes/\">\n  </Folder>"), "{kept}");
    }

    #[test]
    fn removes_a_project_from_a_sln_by_hand() {
        let text = "\nMicrosoft Visual Studio Solution File, Format Version 12.00\n\
Project(\"{FAE04EC0-301F-11D3-BF4B-00C04F79EFBC}\") = \"Velho\", \"Velho\\Velho.csproj\", \"{11111111-1111-1111-1111-111111111111}\"\n\
EndProject\n\
Project(\"{FAE04EC0-301F-11D3-BF4B-00C04F79EFBC}\") = \"Loja\", \"Loja\\Loja.csproj\", \"{22222222-2222-2222-2222-222222222222}\"\n\
EndProject\n\
Global\n\
\tGlobalSection(ProjectConfigurationPlatforms) = postSolution\n\
\t\t{11111111-1111-1111-1111-111111111111}.Debug|Any CPU.Build.0 = Debug|Any CPU\n\
\t\t{22222222-2222-2222-2222-222222222222}.Debug|Any CPU.Build.0 = Debug|Any CPU\n\
\tEndGlobalSection\n\
EndGlobal\n";
        let kept = remove_from_sln(text, |path| path == "Velho\\Velho.csproj");
        assert!(!kept.contains("Velho") && !kept.contains("11111111"), "{kept}");
        assert!(kept.contains("Loja\\Loja.csproj") && kept.contains("22222222"));
        assert!(kept.contains("EndProject\nGlobal\n"));
    }
}
