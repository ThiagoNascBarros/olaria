//! Solution configurations and platforms ("Debug|Any CPU"), as the Configuration Manager of
//! Visual Studio shows them, read from and written to `.sln` and `.slnx`.

mod plan;
mod sln;
mod slnx;
#[cfg(test)]
mod tests;

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

pub use plan::{BuildStep, build_plan, each_project};

use crate::support::fs::write_atomic;

pub const ANY_CPU: &str = "Any CPU";

/// A configuration and a platform: `Debug|Any CPU`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BuildConfig {
    pub configuration: String,
    pub platform: String,
}

impl BuildConfig {
    pub fn new(configuration: impl Into<String>, platform: impl Into<String>) -> Self {
        Self { configuration: configuration.into(), platform: platform.into() }
    }

    pub fn debug() -> Self {
        Self::new("Debug", ANY_CPU)
    }

    /// The platform as MSBuild wants it for a project: `Any CPU` is `AnyCPU`.
    pub fn project_platform(&self) -> String {
        match self.platform.eq_ignore_ascii_case(ANY_CPU) {
            true => "AnyCPU".into(),
            false => self.platform.clone(),
        }
    }

    fn key(&self) -> String {
        format!("{}|{}", self.configuration, self.platform)
    }

    fn parse(text: &str) -> Option<Self> {
        let (configuration, platform) = text.trim().split_once('|')?;
        Some(Self::new(configuration.trim(), platform.trim()))
    }
}

impl Default for BuildConfig {
    fn default() -> Self {
        Self::debug()
    }
}

/// What one project uses for one solution configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectConfig {
    pub config: BuildConfig,
    /// "Compilar" is checked.
    pub build: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolutionConfigs {
    pub configurations: Vec<String>,
    pub platforms: Vec<String>,
    /// The projects, by `.csproj`, in the order of the solution.
    pub projects: Vec<PathBuf>,
    /// For each solution pair and project, what the project uses. Missing = the same names, built.
    pub mapping: BTreeMap<(BuildConfig, PathBuf), ProjectConfig>,
    /// An `.slnx` without `<Configurations>`: Debug, Release and Any CPU are implicit.
    pub implicit: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("Não foi possível ler {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("Não foi possível gravar {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
    #[error("{0}")]
    Invalid(String),
    #[error("O nome não pode ficar vazio nem ter | ou aspas.")]
    BadName,
    #[error("Já existe {0}.")]
    Exists(String),
    #[error("A solução precisa de pelo menos uma configuração e uma plataforma.")]
    LastOne,
    #[error("Só soluções .sln e .slnx têm configurações.")]
    Unsupported,
}

/// Which list an edit is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigList {
    Configuration,
    Platform,
}

impl SolutionConfigs {
    /// What a solution without anything written uses: Debug and Release, Any CPU.
    pub fn implicit(projects: Vec<PathBuf>) -> Self {
        Self {
            configurations: vec!["Debug".into(), "Release".into()],
            platforms: vec![ANY_CPU.into()],
            projects,
            mapping: BTreeMap::new(),
            implicit: true,
        }
    }

    pub fn read(file: &Path) -> Result<Self, ConfigError> {
        let text = read_text(file)?;
        let root = file.parent().unwrap_or(Path::new("/"));
        match extension(file).as_str() {
            "sln" => sln::read(&text, root),
            "slnx" => slnx::read(&text, root),
            _ => Err(ConfigError::Unsupported),
        }
    }

    /// Writes the configurations back, touching only their sections.
    pub fn write(&self, file: &Path) -> Result<(), ConfigError> {
        let text = read_text(file)?;
        let root = file.parent().unwrap_or(Path::new("/"));
        let new = match extension(file).as_str() {
            "sln" => sln::write(&text, root, self)?,
            "slnx" => slnx::write(&text, root, self)?,
            _ => return Err(ConfigError::Unsupported),
        };
        let bom = if fs::read(file).is_ok_and(|bytes| bytes.starts_with(b"\xef\xbb\xbf")) {
            "\u{feff}"
        } else {
            ""
        };
        write_atomic(file, format!("{bom}{new}").as_bytes())
            .map_err(|source| ConfigError::Write { path: file.to_path_buf(), source })
    }

    /// Every solution pair, configurations first, as the lists show them.
    pub fn pairs(&self) -> Vec<BuildConfig> {
        let mut pairs = Vec::new();
        for configuration in &self.configurations {
            for platform in &self.platforms {
                pairs.push(BuildConfig::new(configuration.clone(), platform.clone()));
            }
        }
        pairs
    }

    /// What `project` uses when the solution is on `solution`.
    pub fn project(&self, solution: &BuildConfig, project: &Path) -> ProjectConfig {
        self.mapping
            .get(&(solution.clone(), project.to_path_buf()))
            .cloned()
            .unwrap_or_else(|| ProjectConfig { config: solution.clone(), build: true })
    }

    pub fn set_project(&mut self, solution: &BuildConfig, project: &Path, config: ProjectConfig) {
        self.mapping.insert((solution.clone(), project.to_path_buf()), config);
    }

    /// Every project is built with the solution's own names: one `dotnet build` of the solution
    /// does it.
    pub fn is_trivial(&self, solution: &BuildConfig) -> bool {
        self.projects.iter().all(|project| {
            let used = self.project(solution, project);
            used.build
                && used.config.configuration == solution.configuration
                && same_platform(&used.config.platform, &solution.platform)
        })
    }

    fn list_mut(&mut self, list: ConfigList) -> &mut Vec<String> {
        match list {
            ConfigList::Configuration => &mut self.configurations,
            ConfigList::Platform => &mut self.platforms,
        }
    }

    /// `<Novo...>`: a configuration or platform copied from `from`. Each project gets a new one
    /// of the same name when `for_projects`, else keeps what `from` used.
    pub fn add(
        &mut self,
        list: ConfigList,
        name: &str,
        from: Option<&str>,
        for_projects: bool,
    ) -> Result<(), ConfigError> {
        let name = valid_name(name)?;
        if self.list_mut(list).iter().any(|other| other.eq_ignore_ascii_case(&name)) {
            return Err(ConfigError::Exists(name));
        }
        let copies: Vec<((BuildConfig, PathBuf), ProjectConfig)> = match from {
            Some(from) => self
                .pairs()
                .into_iter()
                .filter(|pair| part(pair, list) == from)
                .flat_map(|pair| {
                    self.projects.iter().map(move |project| (pair.clone(), project.clone()))
                })
                .map(|(pair, project)| {
                    let mut used = self.project(&pair, &project);
                    let mut new_pair = pair.clone();
                    set_part(&mut new_pair, list, &name);
                    if for_projects {
                        set_part(&mut used.config, list, &name);
                    }
                    ((new_pair, project), used)
                })
                .collect(),
            None => Vec::new(),
        };
        self.list_mut(list).push(name);
        self.mapping.extend(copies);
        self.implicit = false;
        Ok(())
    }

    /// `<Editar...>` › Renomear: the solution's own and the projects that use the same name.
    pub fn rename(&mut self, list: ConfigList, old: &str, new: &str) -> Result<(), ConfigError> {
        let new = valid_name(new)?;
        let names = self.list_mut(list);
        if names.iter().any(|other| other.eq_ignore_ascii_case(&new) && other != old) {
            return Err(ConfigError::Exists(new));
        }
        let Some(slot) = names.iter_mut().find(|name| *name == old) else { return Ok(()) };
        *slot = new.clone();
        // Pairs that had no entry keep "the same names", so they are written out first.
        let explicit: Vec<_> = self
            .pairs()
            .into_iter()
            .filter(|pair| part(pair, list) == new)
            .flat_map(|pair| {
                self.projects.iter().map(move |project| (pair.clone(), project.clone()))
            })
            .collect();
        let old_mapping = std::mem::take(&mut self.mapping);
        for ((mut pair, project), mut used) in old_mapping {
            if part(&pair, list) == old {
                set_part(&mut pair, list, &new);
            }
            if part(&used.config, list) == old {
                set_part(&mut used.config, list, &new);
            }
            self.mapping.insert((pair, project), used);
        }
        for (pair, project) in explicit {
            self.mapping
                .entry((pair.clone(), project))
                .or_insert(ProjectConfig { config: pair, build: true });
        }
        self.implicit = false;
        Ok(())
    }

    /// `<Editar...>` › Remover. The last one stays.
    pub fn remove(&mut self, list: ConfigList, name: &str) -> Result<(), ConfigError> {
        let names = self.list_mut(list);
        if names.len() <= 1 {
            return Err(ConfigError::LastOne);
        }
        names.retain(|other| other != name);
        self.mapping.retain(|(pair, _), _| part(pair, list) != name);
        self.implicit = false;
        Ok(())
    }
}

fn part(config: &BuildConfig, list: ConfigList) -> &str {
    match list {
        ConfigList::Configuration => &config.configuration,
        ConfigList::Platform => &config.platform,
    }
}

fn set_part(config: &mut BuildConfig, list: ConfigList, value: &str) {
    match list {
        ConfigList::Configuration => config.configuration = value.to_owned(),
        ConfigList::Platform => config.platform = value.to_owned(),
    }
}

/// `Any CPU` and `AnyCPU` are the same platform.
pub fn same_platform(a: &str, b: &str) -> bool {
    let squash = |text: &str| text.replace(' ', "").to_ascii_lowercase();
    squash(a) == squash(b)
}

fn valid_name(name: &str) -> Result<String, ConfigError> {
    let name = name.trim();
    if name.is_empty() || name.contains(['|', '"', '<', '>']) {
        return Err(ConfigError::BadName);
    }
    Ok(name.to_owned())
}

fn extension(file: &Path) -> String {
    file.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn read_text(file: &Path) -> Result<String, ConfigError> {
    let bytes =
        fs::read(file).map_err(|source| ConfigError::Read { path: file.to_path_buf(), source })?;
    Ok(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_owned())
}

/// `Loja.Api/Loja.Api.csproj` or `Loja.Api\Loja.Api.csproj` under `root`, made absolute.
fn project_path(root: &Path, relative: &str) -> PathBuf {
    crate::dotnet::solution::normalize(&root.join(relative.replace('\\', "/")))
}
