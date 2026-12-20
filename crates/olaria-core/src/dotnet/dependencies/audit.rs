//! Package audit with `dotnet list package --vulnerable | --deprecated | --outdated --format json`.
//! Needs the network; slow (seconds per project), so it runs in the background, one project at
//! a time, and its failure is silent.

use std::path::Path;

use serde_json::Value;

use super::{PackageFlag, Severity};
use crate::dotnet::{Dotnet, DotnetError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Vulnerable,
    Deprecated,
    Outdated,
}

impl Check {
    pub const ALL: [Self; 3] = [Self::Vulnerable, Self::Deprecated, Self::Outdated];

    fn option(self) -> &'static str {
        match self {
            Self::Vulnerable => "--vulnerable",
            Self::Deprecated => "--deprecated",
            Self::Outdated => "--outdated",
        }
    }
}

/// The flags found, by package id. Only direct packages.
pub fn parse(text: &str) -> Vec<(String, PackageFlag)> {
    let Ok(json) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    let mut flags = Vec::new();
    let packages = json["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|project| project["frameworks"].as_array().into_iter().flatten())
        .flat_map(|framework| framework["topLevelPackages"].as_array().into_iter().flatten());
    for package in packages {
        let Some(id) = package["id"].as_str() else { continue };
        let mut add = |flag| {
            if !flags.iter().any(|(other, existing)| other == id && *existing == flag) {
                flags.push((id.to_owned(), flag));
            }
        };
        for vulnerability in package["vulnerabilities"].as_array().into_iter().flatten() {
            add(PackageFlag::Vulnerable {
                severity: Severity::parse(vulnerability["severity"].as_str().unwrap_or("")),
                url: vulnerability["advisoryurl"].as_str().unwrap_or("").to_owned(),
            });
        }
        if let Some(reasons) = package["deprecationReasons"].as_array() {
            let alternative = package["alternativePackage"]["id"].as_str().map(str::to_owned);
            add(PackageFlag::Deprecated {
                reasons: reasons.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
                alternative,
            });
        }
        if let (Some(latest), Some(resolved)) =
            (package["latestVersion"].as_str(), package["resolvedVersion"].as_str())
            && latest != resolved
        {
            add(PackageFlag::Outdated { latest: latest.to_owned() });
        }
    }
    flags
}

/// Runs the three checks on a restored project. An error means no network or no restore.
pub fn run(
    dotnet: &Dotnet,
    project_file: &Path,
) -> Result<Vec<(String, PackageFlag)>, DotnetError> {
    let dir = project_file.parent().unwrap_or(Path::new("/"));
    let project = project_file.to_string_lossy();
    let mut flags = Vec::new();
    for check in Check::ALL {
        let args = ["list", project.as_ref(), "package", check.option(), "--format", "json"];
        flags.extend(parse(&dotnet.capture(&args, dir)?));
    }
    Ok(flags)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/dependencies");

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{FIXTURES}/{name}")).unwrap()
    }

    #[test]
    fn reads_vulnerabilities() {
        let flags = parse(&fixture("list-vulnerable.json"));
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].0, "Newtonsoft.Json");
        assert!(matches!(
            &flags[0].1,
            PackageFlag::Vulnerable { severity: Severity::High, url } if url.contains("GHSA")
        ));
    }

    #[test]
    fn reads_newer_versions() {
        let flags = parse(&fixture("list-outdated.json"));
        assert_eq!(
            flags[1],
            ("Serilog.Sinks.Console".into(), PackageFlag::Outdated { latest: "6.1.2".into() })
        );
    }

    #[test]
    fn reads_deprecation_with_alternative() {
        let text = r#"{"version":1,"projects":[{"path":"/a.csproj","frameworks":[{"framework":"net10.0",
            "topLevelPackages":[{"id":"Velho","requestedVersion":"1.0.0","resolvedVersion":"1.0.0",
            "deprecationReasons":["Legacy"],"alternativePackage":{"id":"Novo","versionRange":">= 2.0.0"}}]}]}]}"#;
        assert_eq!(
            parse(text),
            [(
                "Velho".into(),
                PackageFlag::Deprecated {
                    reasons: vec!["Legacy".into()],
                    alternative: Some("Novo".into())
                }
            )]
        );
    }

    #[test]
    fn garbage_and_projects_without_findings_give_nothing() {
        assert!(parse("Erro: sem rede").is_empty());
        assert!(parse(r#"{"version":1,"projects":[{"path":"/a.csproj"}]}"#).is_empty());
    }
}
