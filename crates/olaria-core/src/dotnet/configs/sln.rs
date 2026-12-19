//! `GlobalSection(SolutionConfigurationPlatforms)` and `GlobalSection(ProjectConfigurationPlatforms)`
//! of a `.sln`.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use super::{BuildConfig, ConfigError, ProjectConfig, SolutionConfigs, project_path};

const SOLUTION_FOLDER: &str = "2150E333-8FDC-42A3-9474-1A3956D46DE8";
const SOLUTION_SECTION: &str = "GlobalSection(SolutionConfigurationPlatforms)";
const PROJECT_SECTION: &str = "GlobalSection(ProjectConfigurationPlatforms)";

/// The projects of the file, by GUID (upper case, no braces), in order.
fn projects(text: &str, root: &Path) -> Vec<(String, PathBuf)> {
    text.lines()
        .map(str::trim)
        .filter(|line| line.starts_with("Project("))
        .filter_map(|line| {
            let mut quoted = line.split('"').skip(1).step_by(2);
            let (kind, _name, path, id) =
                (quoted.next()?, quoted.next()?, quoted.next()?, quoted.next()?);
            (guid(kind) != SOLUTION_FOLDER).then(|| (guid(id), project_path(root, path)))
        })
        .collect()
}

fn guid(text: &str) -> String {
    text.trim().trim_matches(['{', '}']).to_uppercase()
}

/// The lines of one global section, trimmed.
fn section<'a>(text: &'a str, name: &str) -> Option<Vec<&'a str>> {
    let mut lines = text.lines().map(str::trim);
    lines.find(|line| line.starts_with(name))?;
    Some(lines.take_while(|line| !line.starts_with("EndGlobalSection")).collect())
}

pub(super) fn read(text: &str, root: &Path) -> Result<SolutionConfigs, ConfigError> {
    if !text.contains("Microsoft Visual Studio Solution File") {
        return Err(ConfigError::Invalid("falta o cabeçalho do Visual Studio".into()));
    }
    let projects = projects(text, root);
    let files: Vec<PathBuf> = projects.iter().map(|(_, file)| file.clone()).collect();
    let Some(pairs) = section(text, SOLUTION_SECTION) else {
        return Ok(SolutionConfigs { implicit: false, ..SolutionConfigs::implicit(files) });
    };
    let mut configs = SolutionConfigs {
        configurations: Vec::new(),
        platforms: Vec::new(),
        projects: files,
        mapping: BTreeMap::new(),
        implicit: false,
    };
    for pair in pairs.iter().filter_map(|line| line.split_once('=')).map(|(key, _)| key) {
        let Some(pair) = BuildConfig::parse(pair) else { continue };
        if !configs.configurations.contains(&pair.configuration) {
            configs.configurations.push(pair.configuration);
        }
        if !configs.platforms.contains(&pair.platform) {
            configs.platforms.push(pair.platform);
        }
    }
    let by_id: HashMap<&str, &PathBuf> =
        projects.iter().map(|(id, file)| (id.as_str(), file)).collect();
    let mut active: BTreeMap<(BuildConfig, PathBuf), BuildConfig> = BTreeMap::new();
    let mut built: Vec<(BuildConfig, PathBuf)> = Vec::new();
    for line in section(text, PROJECT_SECTION).unwrap_or_default() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim();
        let Some((id, rest)) = key.split_once('.') else { continue };
        let Some(project) = by_id.get(guid(id).as_str()) else { continue };
        if let Some(pair) = rest.strip_suffix(".ActiveCfg").and_then(BuildConfig::parse)
            && let Some(used) = BuildConfig::parse(value)
        {
            active.insert((pair, (*project).clone()), used);
        } else if let Some(pair) = rest.strip_suffix(".Build.0").and_then(BuildConfig::parse) {
            built.push((pair, (*project).clone()));
        }
    }
    for (key, config) in active {
        let build = built.contains(&key);
        configs.mapping.insert(key, ProjectConfig { config, build });
    }
    Ok(configs)
}

pub(super) fn write(
    text: &str,
    root: &Path,
    configs: &SolutionConfigs,
) -> Result<String, ConfigError> {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let ids: HashMap<PathBuf, String> =
        projects(text, root).into_iter().map(|(id, file)| (file, id)).collect();
    let mut pairs = configs.pairs();
    pairs.sort_by_key(BuildConfig::key);

    let mut solution = vec![format!("\t{SOLUTION_SECTION} = preSolution")];
    solution.extend(pairs.iter().map(|pair| format!("\t\t{0} = {0}", pair.key())));
    solution.push("\tEndGlobalSection".into());

    let mut project = vec![format!("\t{PROJECT_SECTION} = postSolution")];
    for file in &configs.projects {
        let Some(id) = ids.get(file) else { continue };
        for pair in &pairs {
            let used = configs.project(pair, file);
            let (key, value) = (pair.key(), used.config.key());
            project.push(format!("\t\t{{{id}}}.{key}.ActiveCfg = {value}"));
            if used.build {
                project.push(format!("\t\t{{{id}}}.{key}.Build.0 = {value}"));
            }
        }
    }
    project.push("\tEndGlobalSection".into());

    let mut lines: Vec<String> =
        text.lines().map(|line| line.trim_end_matches('\r').to_owned()).collect();
    let solution_at = replace_section(&mut lines, SOLUTION_SECTION, solution.clone());
    let solution_at = match solution_at {
        Some(at) => at,
        None => {
            let global = lines
                .iter()
                .position(|line| line.trim() == "Global")
                .ok_or_else(|| ConfigError::Invalid("falta a seção Global".into()))?;
            let at = global + 1;
            lines.splice(at..at, solution.clone());
            at + solution.len() - 1
        }
    };
    if replace_section(&mut lines, PROJECT_SECTION, project.clone()).is_none() {
        let at = solution_at + 1;
        lines.splice(at..at, project);
    }
    let mut out = lines.join(newline);
    if text.ends_with('\n') {
        out.push_str(newline);
    }
    Ok(out)
}

/// Replaces the section, keeping its place. The index of its last line, or `None` if absent.
fn replace_section(lines: &mut Vec<String>, name: &str, new: Vec<String>) -> Option<usize> {
    let start = lines.iter().position(|line| line.trim().starts_with(name))?;
    let end = start
        + lines[start..].iter().position(|line| line.trim().starts_with("EndGlobalSection"))?;
    let count = new.len();
    lines.splice(start..=end, new);
    Some(start + count - 1)
}
