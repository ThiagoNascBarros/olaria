//! What "Compilar" runs for the active configuration: one build of the solution, or one per
//! project when the projects use other names or are not built.

use std::path::{Path, PathBuf};

use super::{ANY_CPU, BuildConfig, SolutionConfigs, same_platform};

/// One `dotnet build`: its target, configuration and platform (`None`: the default, Any CPU).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildStep {
    pub target: PathBuf,
    pub configuration: String,
    pub platform: Option<String>,
}

impl BuildStep {
    /// A project built on its own, with what the solution maps it to.
    pub fn project(target: &Path, config: &BuildConfig) -> Self {
        let platform =
            (!same_platform(&config.platform, ANY_CPU)).then(|| config.project_platform());
        Self { target: target.to_path_buf(), configuration: config.configuration.clone(), platform }
    }

    fn solution(target: &Path, config: &BuildConfig) -> Self {
        let platform = (!same_platform(&config.platform, ANY_CPU)).then(|| config.platform.clone());
        Self { target: target.to_path_buf(), configuration: config.configuration.clone(), platform }
    }
}

pub fn build_plan(
    solution: &Path,
    configs: &SolutionConfigs,
    active: &BuildConfig,
) -> Vec<BuildStep> {
    match configs.is_trivial(active) {
        true => vec![BuildStep::solution(solution, active)],
        false => each_project(configs, active),
    }
}

/// One build per project that "Compilar" marks, with what the solution maps it to.
pub fn each_project(configs: &SolutionConfigs, active: &BuildConfig) -> Vec<BuildStep> {
    configs
        .projects
        .iter()
        .map(|project| (project, configs.project(active, project)))
        .filter(|(_, used)| used.build)
        .map(|(project, used)| BuildStep::project(project, &used.config))
        .collect()
}
