//! The packages of every project of a solution, as "Gerenciar Pacotes NuGet para a Solução" shows
//! them: one row per package, with the version each project uses.

use std::{
    cmp::Ordering,
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::{InstalledPackage, NuGetError, json_body};
use crate::dotnet::{
    Dotnet,
    dependencies::{PackageFlag, audit},
};

/// One package of the solution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SolutionPackageRow {
    pub id: String,
    /// Project file → version it references.
    pub per_project: BTreeMap<PathBuf, String>,
    /// Newest version on the source, when newer than one of the projects'.
    pub latest: Option<String>,
    pub flags: Vec<PackageFlag>,
}

impl SolutionPackageRow {
    /// Projects use more than one version.
    pub fn needs_consolidation(&self) -> bool {
        let mut versions = self.per_project.values();
        let first = versions.next();
        versions.any(|version| Some(version) != first)
    }

    pub fn has_update(&self) -> bool {
        let Some(latest) = &self.latest else { return false };
        self.per_project.values().any(|version| compare(version, latest) == Ordering::Less)
    }

    /// The highest version in use.
    pub fn highest(&self) -> Option<&str> {
        self.per_project.values().max_by(|a, b| compare(a, b)).map(String::as_str)
    }

    /// "4.0.0", or "Várias" when the projects differ.
    pub fn shown_version(&self) -> String {
        match self.needs_consolidation() {
            true => "Várias".into(),
            false => self.per_project.values().next().cloned().unwrap_or_default(),
        }
    }

    pub fn is_vulnerable(&self) -> bool {
        self.flags.iter().any(|flag| matches!(flag, PackageFlag::Vulnerable { .. }))
    }
}

/// Compares NuGet versions number by number; a pre-release comes before its release.
pub fn compare(a: &str, b: &str) -> Ordering {
    let split = |text: &str| {
        let (numbers, label) = text.split_once('-').map_or((text, None), |(n, l)| (n, Some(l)));
        let numbers: Vec<u64> = numbers.split('.').map(|part| part.parse().unwrap_or(0)).collect();
        (numbers, label.map(str::to_owned))
    };
    let ((mut left, left_label), (mut right, right_label)) = (split(a), split(b));
    let length = left.len().max(right.len());
    left.resize(length, 0);
    right.resize(length, 0);
    left.cmp(&right).then_with(|| match (left_label, right_label) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(l), Some(r)) => l.cmp(&r),
    })
}

/// One row per package, from what each project references.
pub fn aggregate(projects: &[(PathBuf, Vec<InstalledPackage>)]) -> Vec<SolutionPackageRow> {
    let mut rows: BTreeMap<String, SolutionPackageRow> = BTreeMap::new();
    for (project, packages) in projects {
        for package in packages {
            let key = package.id.to_lowercase();
            let row = rows.entry(key).or_insert_with(|| SolutionPackageRow {
                id: package.id.clone(),
                ..SolutionPackageRow::default()
            });
            row.per_project.insert(project.clone(), package.version.clone());
            if let Some(latest) = &package.latest {
                let newer = row.latest.as_ref().is_none_or(|known| compare(known, latest).is_lt());
                if newer {
                    row.latest = Some(latest.clone());
                }
            }
        }
    }
    rows.into_values().collect()
}

/// "Atualizações": vulnerable ones first, then by name.
pub fn updates(rows: &[SolutionPackageRow]) -> Vec<&SolutionPackageRow> {
    let mut found: Vec<_> = rows.iter().filter(|row| row.has_update()).collect();
    found.sort_by_key(|row| (!row.is_vulnerable(), row.id.to_lowercase()));
    found
}

/// "Consolidar": packages with more than one version.
pub fn to_consolidate(rows: &[SolutionPackageRow]) -> Vec<&SolutionPackageRow> {
    rows.iter().filter(|row| row.needs_consolidation()).collect()
}

/// `dotnet list <solução> package`: every project in one call, with the newest versions
/// (`prerelease` includes previews) and the vulnerabilities when the sources answer.
pub fn installed_in_solution(
    dotnet: &Dotnet,
    solution: &Path,
    prerelease: bool,
) -> Result<Vec<SolutionPackageRow>, NuGetError> {
    let folder = solution.parent().unwrap_or(solution);
    let file = solution.to_string_lossy();
    let list = |check: Option<&str>| {
        let mut arguments = vec!["list", &file, "package"];
        arguments.extend(check);
        arguments.extend(["--format", "json"]);
        if prerelease && check == Some("--outdated") {
            arguments.push("--include-prerelease");
        }
        dotnet.capture(&arguments, folder)
    };
    let mut projects = parse_projects(&list(None)?)?;
    // Without network, what is installed is still shown.
    let newer = list(Some("--outdated")).ok().and_then(|text| parse_projects(&text).ok());
    for (project, packages) in newer.unwrap_or_default() {
        let Some((_, known)) = projects.iter_mut().find(|(path, _)| *path == project) else {
            continue;
        };
        for package in packages {
            if let Some(old) = known.iter_mut().find(|old| old.id == package.id) {
                old.latest = package.latest;
            }
        }
    }
    let mut rows = aggregate(&projects);
    let flags = list(Some("--vulnerable")).map(|text| audit::parse(json_body(&text)));
    apply_flags(&mut rows, &flags.unwrap_or_default());
    Ok(rows)
}

/// The vulnerabilities of the audit, on the rows of their packages.
pub fn apply_flags(rows: &mut [SolutionPackageRow], flags: &[(String, PackageFlag)]) {
    for (id, flag) in flags {
        let row = rows.iter_mut().find(|row| row.id.eq_ignore_ascii_case(id));
        if let Some(row) = row.filter(|row| !row.flags.contains(flag)) {
            row.flags.push(flag.clone());
        }
    }
}

/// The `projects` of `dotnet list package --format json`, by project file.
pub fn parse_projects(text: &str) -> serde_json::Result<Vec<(PathBuf, Vec<InstalledPackage>)>> {
    let result: Value = serde_json::from_str(json_body(text))?;
    let mut projects = Vec::new();
    for project in result["projects"].as_array().into_iter().flatten() {
        let Some(path) = project["path"].as_str() else { continue };
        let mut packages: Vec<InstalledPackage> = Vec::new();
        let frameworks = project["frameworks"].as_array().into_iter().flatten();
        for package in
            frameworks.flat_map(|f| f["topLevelPackages"].as_array().into_iter().flatten())
        {
            let field = |name: &str| package[name].as_str().map(str::to_owned);
            let Some(id) = field("id") else { continue };
            if packages.iter().any(|known| known.id == id) {
                continue;
            }
            let version = field("requestedVersion").or_else(|| field("resolvedVersion"));
            packages.push(InstalledPackage {
                id,
                version: version.unwrap_or_default(),
                latest: field("latestVersion"),
            });
        }
        projects.push((PathBuf::from(path), packages));
    }
    Ok(projects)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(id: &str, version: &str, latest: Option<&str>) -> InstalledPackage {
        InstalledPackage { id: id.into(), version: version.into(), latest: latest.map(Into::into) }
    }

    #[test]
    fn versions_compare_by_number_and_prerelease() {
        assert_eq!(compare("4.10.0", "4.9.2"), Ordering::Greater);
        assert_eq!(compare("4.1", "4.1.0"), Ordering::Equal);
        assert_eq!(compare("5.0.0-rc.1", "5.0.0"), Ordering::Less);
        assert_eq!(compare("1.0.0-beta", "1.0.0-alpha"), Ordering::Greater);
    }

    #[test]
    fn rows_group_projects_and_find_what_to_consolidate() {
        let (api, worker) = (PathBuf::from("/s/Api.csproj"), PathBuf::from("/s/Worker.csproj"));
        let projects = vec![
            (
                api.clone(),
                vec![package("Serilog", "4.0.0", Some("4.1.0")), package("xunit", "2.9.2", None)],
            ),
            (
                worker.clone(),
                vec![package("serilog", "4.1.0", None), package("xunit", "2.9.2", None)],
            ),
        ];
        let rows = aggregate(&projects);
        assert_eq!(rows.len(), 2);
        let serilog = &rows[0];
        assert_eq!(serilog.id, "Serilog");
        assert_eq!(serilog.per_project[&api], "4.0.0");
        assert_eq!(serilog.per_project[&worker], "4.1.0");
        assert!(serilog.needs_consolidation());
        assert!(serilog.has_update());
        assert_eq!(serilog.shown_version(), "Várias");
        assert_eq!(serilog.highest(), Some("4.1.0"));
        assert!(!rows[1].needs_consolidation());
        assert!(!rows[1].has_update());
        assert_eq!(updates(&rows).len(), 1);
        assert_eq!(to_consolidate(&rows).len(), 1);
    }

    #[test]
    fn list_of_a_solution_keeps_each_project() {
        let text = r#"{"projects": [
            {"path": "/s/Api/Api.csproj", "frameworks": [{"framework": "net10.0", "topLevelPackages": [
                {"id": "Serilog", "requestedVersion": "4.0.0", "resolvedVersion": "4.0.0", "latestVersion": "4.1.0"}]}]},
            {"path": "/s/Lib/Lib.csproj"}]}"#;
        let projects = parse_projects(text).unwrap();
        assert_eq!(projects.len(), 2);
        assert_eq!(projects[0].0, Path::new("/s/Api/Api.csproj"));
        assert_eq!(projects[0].1[0].latest.as_deref(), Some("4.1.0"));
        assert!(projects[1].1.is_empty());
    }
}
