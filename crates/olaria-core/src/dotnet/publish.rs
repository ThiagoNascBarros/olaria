//! Publish profiles (`Properties/PublishProfiles/*.pubxml`) and the `dotnet publish` that uses
//! them, as Visual Studio's "Publicar" page does for the "Pasta" target.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use thiserror::Error;

use super::{
    commands::Verbosity,
    csproj::{Csproj, CsprojEdit, CsprojError, Scope, apply},
};
use crate::support::fs::write_atomic;

#[derive(Debug, Error)]
pub enum PublishError {
    #[error("Não foi possível ler ou gravar {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Profile(#[from] CsprojError),
    #[error("Já existe o perfil {0}.")]
    Exists(String),
    #[error("O nome do perfil não pode ficar vazio nem ter / ou \\.")]
    BadName,
}

/// Runtimes offered in "Runtime de destino", with Visual Studio's names. The empty one is
/// "Portátil": the app runs wherever .NET is installed.
pub const RUNTIMES: [(&str, &str); 9] = [
    ("", "Portátil"),
    ("linux-x64", "linux-x64"),
    ("linux-arm64", "linux-arm64"),
    ("linux-musl-x64", "linux-musl-x64"),
    ("win-x64", "win-x64"),
    ("win-x86", "win-x86"),
    ("win-arm64", "win-arm64"),
    ("osx-x64", "osx-x64"),
    ("osx-arm64", "osx-arm64"),
];

/// The settings of a "Pasta" profile that the page edits. Other properties of the file stay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublishProfile {
    /// The file name without `.pubxml`; `dotnet publish -p:PublishProfile=` takes it.
    pub name: String,
    pub file: PathBuf,
    pub configuration: String,
    pub target_framework: String,
    /// "Modo de implantação": autocontido carries .NET with the app.
    pub self_contained: bool,
    /// Empty for "Portátil".
    pub runtime: String,
    /// "Local de destino", as written (relative to the project folder or absolute).
    pub publish_dir: String,
    pub single_file: bool,
    pub ready_to_run: bool,
    pub trimmed: bool,
    pub delete_existing: bool,
}

/// What a publish property is called in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Configuration,
    TargetFramework,
    SelfContained,
    Runtime,
    PublishDir,
    SingleFile,
    ReadyToRun,
    Trimmed,
    DeleteExisting,
}

impl Setting {
    fn property(self) -> &'static str {
        match self {
            Self::Configuration => "Configuration",
            Self::TargetFramework => "TargetFramework",
            Self::SelfContained => "SelfContained",
            Self::Runtime => "RuntimeIdentifier",
            Self::PublishDir => "PublishDir",
            Self::SingleFile => "PublishSingleFile",
            Self::ReadyToRun => "PublishReadyToRun",
            Self::Trimmed => "PublishTrimmed",
            Self::DeleteExisting => "DeleteExistingFiles",
        }
    }
}

impl PublishProfile {
    /// The folder the files go to.
    pub fn folder(&self, project: &Path) -> PathBuf {
        let dir = self.publish_dir.replace('\\', "/");
        let base = project.parent().unwrap_or(project);
        base.join(dir.trim_end_matches('/'))
    }

    /// Why this combination cannot be published, as the SDK would refuse it.
    pub fn problem(&self) -> Option<&'static str> {
        let portable = self.runtime.is_empty();
        if portable && (self.single_file || self.ready_to_run || self.trimmed) {
            return Some(
                "Arquivo único, ReadyToRun e corte de código exigem um runtime de destino.",
            );
        }
        if self.trimmed && !self.self_contained {
            return Some("O corte de código não utilizado exige o modo Autocontido.");
        }
        if portable && self.self_contained {
            return Some("O modo Autocontido exige um runtime de destino.");
        }
        None
    }

    /// Text and checked options shown in the summary, in the order of Visual Studio.
    pub fn deployment_label(&self) -> &'static str {
        if self.self_contained { "Autocontido" } else { "Dependente de estrutura" }
    }
}

pub fn profiles_dir(project: &Path) -> PathBuf {
    project.parent().unwrap_or(project).join("Properties").join("PublishProfiles")
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> PublishError + '_ {
    move |source| PublishError::Io { path: path.to_path_buf(), source }
}

fn flag(csproj: &Csproj, name: &str) -> bool {
    csproj.value(name, &Scope::All).is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
}

/// Reads one profile.
pub fn read(file: &Path) -> Result<PublishProfile, PublishError> {
    let text = fs::read_to_string(file).map_err(io_error(file))?;
    let csproj = Csproj::parse(&text)?;
    let value = |name: &str| csproj.value(name, &Scope::All).unwrap_or_default().trim().to_owned();
    Ok(PublishProfile {
        name: file.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        file: file.to_path_buf(),
        configuration: value("Configuration"),
        target_framework: value("TargetFramework"),
        self_contained: flag(&csproj, "SelfContained"),
        runtime: value("RuntimeIdentifier"),
        publish_dir: value("PublishDir"),
        single_file: flag(&csproj, "PublishSingleFile"),
        ready_to_run: flag(&csproj, "PublishReadyToRun"),
        trimmed: flag(&csproj, "PublishTrimmed"),
        delete_existing: flag(&csproj, "DeleteExistingFiles"),
    })
}

/// The project's profiles, by name. Unreadable files are left out.
pub fn list(project: &Path) -> Vec<PublishProfile> {
    let Ok(entries) = fs::read_dir(profiles_dir(project)) else { return Vec::new() };
    let mut profiles: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "pubxml"))
        .filter_map(|path| read(&path).ok())
        .collect();
    profiles.sort_by_key(|profile| profile.name.to_lowercase());
    profiles
}

/// What Visual Studio writes for a new "Pasta" profile, with Linux paths.
fn folder_profile_text(target_framework: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!--
https://go.microsoft.com/fwlink/?LinkID=208121.
-->
<Project>
  <PropertyGroup>
    <Configuration>Release</Configuration>
    <Platform>Any CPU</Platform>
    <PublishDir>bin/Release/{target_framework}/publish/</PublishDir>
    <PublishProtocol>FileSystem</PublishProtocol>
    <_TargetId>Folder</_TargetId>
    <TargetFramework>{target_framework}</TargetFramework>
    <SelfContained>false</SelfContained>
  </PropertyGroup>
</Project>
"#
    )
}

/// "Novo perfil": `FolderProfile.pubxml`, or `FolderProfile1`, `FolderProfile2`... when taken.
pub fn create_folder_profile(
    project: &Path,
    target_framework: &str,
) -> Result<PublishProfile, PublishError> {
    let dir = profiles_dir(project);
    fs::create_dir_all(&dir).map_err(io_error(&dir))?;
    let names = std::iter::once("FolderProfile".to_owned())
        .chain((1..).map(|number| format!("FolderProfile{number}")));
    let file = names.map(|name| dir.join(format!("{name}.pubxml"))).find(|file| !file.exists());
    let Some(file) = file else { unreachable!("there is always a free name") };
    let text = folder_profile_text(target_framework);
    write_atomic(&file, text.as_bytes()).map_err(io_error(&file))?;
    read(&file)
}

/// Writes one setting, keeping everything else in the file byte for byte. A switched-off option
/// and an empty runtime are removed, as Visual Studio does.
pub fn save(file: &Path, setting: Setting, value: &str) -> Result<(), PublishError> {
    let text = fs::read_to_string(file).map_err(io_error(file))?;
    let is_option = !matches!(
        setting,
        Setting::Configuration
            | Setting::TargetFramework
            | Setting::PublishDir
            | Setting::SelfContained
    );
    let value = if is_option && value == "false" { "" } else { value };
    let edit = CsprojEdit::set(setting.property(), Scope::All, value);
    let edited = apply(&text, &[edit])?;
    write_atomic(file, edited.as_bytes()).map_err(io_error(file))
}

/// Renames the file (the profile name is its file name).
pub fn rename(file: &Path, name: &str) -> Result<PathBuf, PublishError> {
    let name = name.trim();
    if name.is_empty() || name.contains(['/', '\\']) {
        return Err(PublishError::BadName);
    }
    let target = file.with_file_name(format!("{name}.pubxml"));
    if target != file && target.exists() {
        return Err(PublishError::Exists(name.to_owned()));
    }
    fs::rename(file, &target).map_err(io_error(file))?;
    Ok(target)
}

pub fn delete(file: &Path) -> Result<(), PublishError> {
    fs::remove_file(file).map_err(io_error(file))
}

/// `dotnet publish` with the profile; the errors come one per line, as in the build.
pub fn publish_args(
    project: &Path,
    profile: &PublishProfile,
    verbosity: Verbosity,
) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = vec!["publish".into(), project.as_os_str().to_owned()];
    arguments.push(format!("-p:PublishProfile={}", profile.name).into());
    arguments.push("-nologo".into());
    arguments.extend(["-v".into(), verbosity.flag().into(), "-tl:off".into()]);
    arguments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Loja.Api.csproj");
        fs::write(&project, "<Project Sdk=\"Microsoft.NET.Sdk.Web\" />").unwrap();
        (dir, project)
    }

    #[test]
    fn creates_a_folder_profile_like_visual_studio() {
        let (_dir, project) = project();
        let profile = create_folder_profile(&project, "net10.0").unwrap();
        assert_eq!(profile.name, "FolderProfile");
        assert_eq!(profile.configuration, "Release");
        assert_eq!(profile.target_framework, "net10.0");
        assert_eq!(profile.publish_dir, "bin/Release/net10.0/publish/");
        assert!(!profile.self_contained);
        assert_eq!(
            profile.folder(&project),
            project.parent().unwrap().join("bin/Release/net10.0/publish")
        );
        let second = create_folder_profile(&project, "net10.0").unwrap();
        assert_eq!(second.name, "FolderProfile1");
        let names: Vec<_> = list(&project).into_iter().map(|profile| profile.name).collect();
        assert_eq!(names, ["FolderProfile", "FolderProfile1"]);
    }

    #[test]
    fn saves_each_setting_without_touching_the_rest() {
        let (_dir, project) = project();
        let file = create_folder_profile(&project, "net10.0").unwrap().file;
        save(&file, Setting::Runtime, "linux-x64").unwrap();
        save(&file, Setting::SelfContained, "true").unwrap();
        save(&file, Setting::SingleFile, "true").unwrap();
        save(&file, Setting::Trimmed, "true").unwrap();
        let profile = read(&file).unwrap();
        assert_eq!(profile.runtime, "linux-x64");
        assert!(profile.self_contained && profile.single_file && profile.trimmed);
        assert_eq!(profile.problem(), None);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("<PublishProtocol>FileSystem</PublishProtocol>"), "{text}");
        assert!(text.contains("LinkID=208121"), "{text}");

        save(&file, Setting::Trimmed, "false").unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("PublishTrimmed"));
        save(&file, Setting::Runtime, "").unwrap();
        let portable = read(&file).unwrap();
        assert_eq!(
            portable.problem(),
            Some("Arquivo único, ReadyToRun e corte de código exigem um runtime de destino.")
        );
    }

    #[test]
    fn checks_combinations_the_sdk_refuses() {
        let base = PublishProfile { runtime: "linux-x64".into(), ..PublishProfile::default() };
        let trimmed = PublishProfile { trimmed: true, ..base.clone() };
        assert_eq!(
            trimmed.problem(),
            Some("O corte de código não utilizado exige o modo Autocontido.")
        );
        let portable = PublishProfile { self_contained: true, ..PublishProfile::default() };
        assert!(portable.problem().is_some());
        assert_eq!(base.deployment_label(), "Dependente de estrutura");
    }

    #[test]
    fn renames_deletes_and_builds_the_command() {
        let (_dir, project) = project();
        let file = create_folder_profile(&project, "net10.0").unwrap().file;
        assert!(matches!(rename(&file, " "), Err(PublishError::BadName)));
        let renamed = rename(&file, "Produção").unwrap();
        assert!(renamed.ends_with("Properties/PublishProfiles/Produção.pubxml"));
        let profile = read(&renamed).unwrap();
        let arguments = publish_args(&project, &profile, Verbosity::Minimal);
        let text: Vec<_> = arguments.iter().map(|it| it.to_string_lossy().into_owned()).collect();
        assert_eq!(text[0], "publish");
        assert_eq!(text[2], "-p:PublishProfile=Produção");
        assert!(text.ends_with(&["-v".into(), "minimal".into(), "-tl:off".into()]));
        create_folder_profile(&project, "net10.0").unwrap();
        assert!(matches!(rename(&renamed, "FolderProfile"), Err(PublishError::Exists(_))));
        delete(&renamed).unwrap();
        assert_eq!(list(&project).len(), 1);
    }
}
