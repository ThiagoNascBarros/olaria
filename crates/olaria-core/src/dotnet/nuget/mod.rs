//! NuGet packages, through the `dotnet` command line.

use std::path::Path;

use serde_json::Value;

use crate::dotnet::{Dotnet, DotnetError};

pub mod central;
pub mod credentials;
pub mod plan;
pub mod solution;
pub mod sources;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageSummary {
    pub id: String,
    pub version: String,
    pub description: String,
    pub owners: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPackage {
    pub id: String,
    pub version: String,
    /// Newest version, when there is one.
    pub latest: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum NuGetError {
    #[error(transparent)]
    Dotnet(#[from] DotnetError),
    #[error("O dotnet respondeu em um formato que não reconheço: {0}")]
    Format(#[from] serde_json::Error),
}

pub fn search(dotnet: &Dotnet, text: &str, cwd: &Path) -> Result<Vec<PackageSummary>, NuGetError> {
    search_in(dotnet, text, cwd, None, false)
}

/// Searches one source (`None`: every enabled one), with previews when `prerelease`.
pub fn search_in(
    dotnet: &Dotnet,
    text: &str,
    cwd: &Path,
    source: Option<&str>,
    prerelease: bool,
) -> Result<Vec<PackageSummary>, NuGetError> {
    let mut arguments = vec![
        "package",
        "search",
        text,
        "--take",
        "30",
        "--format",
        "json",
        "--verbosity",
        "detailed",
    ];
    if let Some(source) = source {
        arguments.extend(["--source", source]);
    }
    if prerelease {
        arguments.push("--prerelease");
    }
    Ok(parse_search(&dotnet.capture(&arguments, cwd)?)?)
}

/// Packages the project references directly, with the available updates.
pub fn installed(dotnet: &Dotnet, project: &Path) -> Result<Vec<InstalledPackage>, NuGetError> {
    let folder = project.parent().unwrap_or(project);
    let project = project.to_string_lossy();
    let list = |extra: &[&str]| {
        let mut arguments = vec!["list", &project, "package", "--format", "json"];
        arguments.extend(extra);
        dotnet.capture(&arguments, folder)
    };
    let mut packages = parse_list(&list(&[])?)?;
    // Without network, the list of what is installed is still valid.
    let outdated = list(&["--outdated"]).ok().and_then(|text| parse_list(&text).ok());
    for newer in outdated.unwrap_or_default() {
        if let Some(package) = packages.iter_mut().find(|package| package.id == newer.id) {
            package.latest = newer.latest;
        }
    }
    Ok(packages)
}

pub(crate) fn json_body(text: &str) -> &str {
    // dotnet sometimes writes a warning before the JSON.
    text.find('{').map_or(text, |start| &text[start..])
}

fn parse_search(text: &str) -> serde_json::Result<Vec<PackageSummary>> {
    let result: Value = serde_json::from_str(json_body(text))?;
    let mut packages: Vec<PackageSummary> = Vec::new();
    let sources = result["searchResult"].as_array().into_iter().flatten();
    for package in sources.flat_map(|source| source["packages"].as_array().into_iter().flatten()) {
        let field = |name: &str| package[name].as_str().unwrap_or_default().to_owned();
        let id = field("id");
        // The same package may come from more than one source.
        if !id.is_empty() && !packages.iter().any(|known| known.id == id) {
            packages.push(PackageSummary {
                id,
                version: field("latestVersion"),
                description: field("description"),
                owners: field("owners"),
            });
        }
    }
    Ok(packages)
}

fn parse_list(text: &str) -> serde_json::Result<Vec<InstalledPackage>> {
    let result: Value = serde_json::from_str(json_body(text))?;
    let mut packages: Vec<InstalledPackage> = Vec::new();
    let projects = result["projects"].as_array().into_iter().flatten();
    let frameworks = projects.flat_map(|p| p["frameworks"].as_array().into_iter().flatten());
    for package in frameworks.flat_map(|f| f["topLevelPackages"].as_array().into_iter().flatten()) {
        let field = |name: &str| package[name].as_str().map(str::to_owned);
        let Some(id) = field("id") else { continue };
        if !packages.iter().any(|known| known.id == id) {
            let version = field("resolvedVersion").or_else(|| field("requestedVersion"));
            packages.push(InstalledPackage {
                id,
                version: version.unwrap_or_default(),
                latest: field("latestVersion"),
            });
        }
    }
    Ok(packages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_result_is_read_once_per_package() {
        let text = r#"aviso
        {"searchResult": [{"packages": [{"id": "A", "latestVersion": "1.0", "description": "x", "owners": "o"}]},
                          {"packages": [{"id": "A", "latestVersion": "0.9"}, {"id": "B", "latestVersion": "2"}]}]}"#;
        let packages = parse_search(text).unwrap();
        let summary: Vec<_> =
            packages.iter().map(|p| (p.id.as_str(), p.version.as_str())).collect();
        assert_eq!(summary, [("A", "1.0"), ("B", "2")]);
        assert!(parse_search("sem json").is_err());
    }

    #[test]
    fn list_reads_projects_without_packages() {
        let text = r#"{"projects": [{"path": "a"}, {"frameworks": [{"framework": "net10.0"},
            {"topLevelPackages": [{"id": "X", "resolvedVersion": "1.2", "latestVersion": "2.0"}]}]}]}"#;
        let expected =
            InstalledPackage { id: "X".into(), version: "1.2".into(), latest: Some("2.0".into()) };
        assert_eq!(parse_list(text).unwrap(), [expected]);
    }
}
