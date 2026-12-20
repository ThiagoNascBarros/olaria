//! `obj/project.assets.json` (format 3): resolved versions, transitive packages, analyzers,
//! framework references and the restore messages, including the NuGet audit (NU1901–NU1904).
//! Only the fields used are read.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::{AnalyzerDep, Dependencies, PackageDep, PackageFlag, Problem, Severity};

const MAX_DEPTH: usize = 8;

pub fn file_of(project_file: &Path) -> PathBuf {
    project_file.parent().unwrap_or(Path::new("/")).join("obj/project.assets.json")
}

#[derive(Debug, Clone)]
struct Library {
    version: String,
    is_package: bool,
    /// Ids of its dependencies.
    dependencies: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Assets {
    /// By target alias (`net10.0`), the libraries by lowercase id.
    targets: BTreeMap<String, BTreeMap<String, Library>>,
    /// Framework references by target alias.
    framework_refs: BTreeMap<String, Vec<String>>,
    /// Analyzer files by package id (lowercase).
    analyzers: BTreeMap<String, Vec<String>>,
    package_folder: Option<PathBuf>,
    problems: Vec<Problem>,
}

pub fn read(file: &Path) -> Option<Assets> {
    parse(&fs::read_to_string(file).ok()?)
}

pub fn parse(text: &str) -> Option<Assets> {
    let json: Value = serde_json::from_str(text).ok()?;
    let mut assets = Assets::default();
    // The keys of `targets` are framework names (`net10.0`, or `.NETCoreApp,Version=v10.0`
    // in old files); `project.frameworks` maps them to the alias.
    let aliases: Vec<String> = json["project"]["frameworks"]
        .as_object()
        .map(|f| f.keys().cloned().collect())
        .unwrap_or_default();
    for (key, libraries) in json["targets"].as_object().into_iter().flatten() {
        if key.contains('/') {
            continue; // Per runtime identifier (`net10.0/linux-x64`): same packages.
        }
        let alias =
            aliases.iter().find(|alias| *alias == key).cloned().unwrap_or_else(|| key.clone());
        let mut found = BTreeMap::new();
        for (name, library) in libraries.as_object().into_iter().flatten() {
            let Some((id, version)) = name.split_once('/') else { continue };
            let dependencies = library["dependencies"]
                .as_object()
                .map(|deps| deps.keys().cloned().collect())
                .unwrap_or_default();
            let is_package = library["type"].as_str() == Some("package");
            found.insert(
                id.to_lowercase(),
                Library { version: version.to_owned(), is_package, dependencies },
            );
        }
        assets.targets.insert(alias, found);
    }
    for (alias, framework) in json["project"]["frameworks"].as_object().into_iter().flatten() {
        let refs = framework["frameworkReferences"]
            .as_object()
            .map(|refs| refs.keys().cloned().collect())
            .unwrap_or_default();
        assets.framework_refs.insert(alias.clone(), refs);
    }
    for (name, library) in json["libraries"].as_object().into_iter().flatten() {
        let Some((id, _)) = name.split_once('/') else { continue };
        let files: Vec<String> = library["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|file| file.starts_with("analyzers/") && file.ends_with(".dll"))
            .filter(|file| !file.contains("/vb/") && !file.contains("/fs/"))
            .map(str::to_owned)
            .collect();
        if !files.is_empty() {
            let path = library["path"].as_str().unwrap_or("").to_owned();
            let files = files.into_iter().map(|file| format!("{path}/{file}")).collect();
            assets.analyzers.insert(id.to_lowercase(), files);
        }
    }
    assets.package_folder = json["packageFolders"]
        .as_object()
        .and_then(|folders| folders.keys().next())
        .map(PathBuf::from);
    for log in json["logs"].as_array().into_iter().flatten() {
        assets.problems.push(Problem {
            code: log["code"].as_str().unwrap_or("").to_owned(),
            error: log["level"].as_str() == Some("Error"),
            message: log["message"].as_str().unwrap_or("").to_owned(),
            package: log["libraryId"].as_str().map(str::to_owned),
        });
    }
    Some(assets)
}

/// Severity of the audit codes: NU1901 low, NU1902 moderate, NU1903 high, NU1904 critical.
fn audit_severity(code: &str) -> Option<Severity> {
    Some(match code {
        "NU1901" => Severity::Low,
        "NU1902" => Severity::Moderate,
        "NU1903" => Severity::High,
        "NU1904" => Severity::Critical,
        _ => return None,
    })
}

fn first_url(message: &str) -> String {
    message.split_whitespace().find(|word| word.starts_with("https://")).unwrap_or("").to_owned()
}

impl Assets {
    fn tree(
        &self,
        libraries: &BTreeMap<String, Library>,
        id: &str,
        seen: &mut HashSet<String>,
        depth: usize,
    ) -> Vec<PackageDep> {
        let Some(library) = libraries.get(&id.to_lowercase()) else { return Vec::new() };
        if depth >= MAX_DEPTH {
            return Vec::new();
        }
        let mut children: Vec<PackageDep> = library
            .dependencies
            .iter()
            .filter_map(|child| {
                let found = libraries.get(&child.to_lowercase()).filter(|l| l.is_package)?;
                // A package that already appears above it would loop forever.
                if !seen.insert(child.to_lowercase()) {
                    return None;
                }
                let transitive = self.tree(libraries, child, seen, depth + 1);
                seen.remove(&child.to_lowercase());
                Some(PackageDep {
                    id: child.clone(),
                    requested: String::new(),
                    resolved: Some(found.version.clone()),
                    transitive,
                    flags: Vec::new(),
                    private_assets: None,
                })
            })
            .collect();
        children.sort_by_key(|child| child.id.to_lowercase());
        children
    }

    /// Completes what the project file gave with the restore result.
    pub fn complete(&self, deps: &mut Dependencies) {
        deps.restored = true;
        deps.problems = self.problems.clone();
        let single = self.targets.len() == 1;
        for framework in &mut deps.frameworks {
            let libraries = self
                .targets
                .get(&framework.moniker)
                .or_else(|| single.then(|| self.targets.values().next()).flatten());
            if let Some(refs) =
                self.framework_refs.get(&framework.moniker).filter(|r| !r.is_empty())
            {
                for name in refs {
                    if !framework.frameworks.contains(name) {
                        framework.frameworks.push(name.clone());
                    }
                }
            }
            let Some(libraries) = libraries else { continue };
            for package in &mut framework.packages {
                let id = package.id.to_lowercase();
                package.resolved = libraries.get(&id).map(|library| library.version.clone());
                let mut seen = HashSet::from([id.clone()]);
                package.transitive = self.tree(libraries, &package.id, &mut seen, 0);
                for problem in self.problems.iter().filter(|p| {
                    p.package
                        .as_deref()
                        .is_some_and(|other| other.eq_ignore_ascii_case(&package.id))
                }) {
                    let flag = match (audit_severity(&problem.code), problem.code.as_str()) {
                        (Some(severity), _) => {
                            PackageFlag::Vulnerable { severity, url: first_url(&problem.message) }
                        }
                        (None, "NU1101" | "NU1102" | "NU1103") => PackageFlag::NotFound,
                        _ => continue,
                    };
                    if !package.flags.contains(&flag) {
                        package.flags.push(flag);
                    }
                }
            }
            // Analyzers of every package in the graph, as the VS node shows them.
            let mut analyzers: Vec<AnalyzerDep> = libraries
                .iter()
                .filter(|(_, library)| library.is_package)
                .flat_map(|(id, _)| {
                    self.analyzers.get(id).into_iter().flatten().map(move |file| (id, file))
                })
                .map(|(id, file)| AnalyzerDep {
                    name: file
                        .rsplit('/')
                        .next()
                        .unwrap_or(file)
                        .trim_end_matches(".dll")
                        .to_owned(),
                    package: id.clone(),
                    path: self.package_folder.as_ref().map(|folder| folder.join(file)),
                })
                .collect();
            analyzers.sort_by_key(|analyzer| analyzer.name.to_lowercase());
            analyzers.dedup_by(|a, b| a.name == b.name);
            framework.analyzers = analyzers;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dotnet::dependencies::{Warning, from_csproj};

    const FIXTURE: &str =
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/dependencies/project.assets.json");

    const APP: &str = r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
<ItemGroup><ProjectReference Include="..\Dominio\Dominio.csproj" /></ItemGroup>
<ItemGroup><PackageReference Include="Newtonsoft.Json" Version="12.0.1" />
<PackageReference Include="Serilog.Sinks.Console" Version="5.0.0" /></ItemGroup></Project>"#;

    fn restored() -> Dependencies {
        let mut deps = from_csproj::parse(APP, Path::new("/tmp/deps/App")).unwrap();
        read(Path::new(FIXTURE)).unwrap().complete(&mut deps);
        deps
    }

    #[test]
    fn resolves_versions_and_transitive_packages() {
        let deps = restored();
        assert!(deps.restored);
        let net = &deps.frameworks[0];
        let console = net.packages.iter().find(|p| p.id == "Serilog.Sinks.Console").unwrap();
        assert_eq!(console.resolved.as_deref(), Some("5.0.0"));
        assert_eq!(console.transitive.len(), 1);
        assert_eq!(console.transitive[0].id, "Serilog");
        assert_eq!(console.transitive[0].version(), "3.1.0");
        assert_eq!(net.frameworks, ["Microsoft.NETCore.App"]);
    }

    #[test]
    fn the_audit_of_the_restore_marks_vulnerable_packages() {
        let deps = restored();
        let json = &deps.frameworks[0].packages[0];
        assert_eq!(json.id, "Newtonsoft.Json");
        assert_eq!(
            json.flags,
            [PackageFlag::Vulnerable {
                severity: Severity::High,
                url: "https://github.com/advisories/GHSA-5crp-9r3c-p9vr".into(),
            }]
        );
        assert_eq!(json.warning(), Some(Warning::Severe));
        assert_eq!(deps.warning(), Some(Warning::Severe));
    }

    #[test]
    fn a_package_missing_from_the_restore_is_not_found() {
        let text = r#"{"version":3,"targets":{"net10.0":{}},"libraries":{},
            "project":{"frameworks":{"net10.0":{}}},
            "logs":[{"code":"NU1101","level":"Error","message":"Unable to find package Nada.","libraryId":"Nada"}]}"#;
        let csproj = r#"<Project><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
            <ItemGroup><PackageReference Include="Nada" Version="1.0.0" /></ItemGroup></Project>"#;
        let mut deps = from_csproj::parse(csproj, Path::new("/x")).unwrap();
        parse(text).unwrap().complete(&mut deps);
        let nada = &deps.frameworks[0].packages[0];
        assert_eq!(nada.resolved, None);
        assert_eq!(nada.flags, [PackageFlag::NotFound]);
        assert!(deps.problems[0].error);
    }

    #[test]
    fn transitive_cycles_stop() {
        let text = r#"{"version":3,"targets":{"net10.0":{
            "A/1.0.0":{"type":"package","dependencies":{"B":"1.0.0"}},
            "B/1.0.0":{"type":"package","dependencies":{"A":"1.0.0"}}}},
            "libraries":{},"project":{"frameworks":{"net10.0":{}}}}"#;
        let csproj = r#"<Project><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
            <ItemGroup><PackageReference Include="A" Version="1.0.0" /></ItemGroup></Project>"#;
        let mut deps = from_csproj::parse(csproj, Path::new("/x")).unwrap();
        parse(text).unwrap().complete(&mut deps);
        let a = &deps.frameworks[0].packages[0];
        assert_eq!(a.transitive[0].id, "B");
        assert!(a.transitive[0].transitive.is_empty());
    }

    #[test]
    fn analyzers_come_from_the_package_files() {
        let text = r#"{"version":3,"targets":{"net10.0":{"Roslynator/4.0.0":{"type":"package"}}},
            "libraries":{"Roslynator/4.0.0":{"type":"package","path":"roslynator/4.0.0",
              "files":["analyzers/dotnet/cs/Roslynator.Analyzers.dll","analyzers/dotnet/vb/Roslynator.VB.dll","lib/x.dll"]}},
            "packageFolders":{"/home/ana/.nuget/packages/":{}},
            "project":{"frameworks":{"net10.0":{"frameworkReferences":{"Microsoft.AspNetCore.App":{}}}}}}"#;
        let csproj = r#"<Project><PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
            <ItemGroup><PackageReference Include="Roslynator" Version="4.0.0" /></ItemGroup></Project>"#;
        let mut deps = from_csproj::parse(csproj, Path::new("/x")).unwrap();
        parse(text).unwrap().complete(&mut deps);
        let net = &deps.frameworks[0];
        assert_eq!(net.analyzers.len(), 1);
        assert_eq!(net.analyzers[0].name, "Roslynator.Analyzers");
        assert!(net.frameworks.contains(&"Microsoft.AspNetCore.App".to_owned()));
    }
}
