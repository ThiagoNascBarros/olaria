//! What the project file asks for, read at once, before any restore.

use std::{
    fs,
    path::{Path, PathBuf},
};

use roxmltree::{Document, Node};

use super::{AssemblyDep, Dependencies, FrameworkDeps, PackageDep, ProjectDep};

/// Reads the project file; `None` if it cannot be read or is not a project.
pub fn read(project_file: &Path) -> Option<Dependencies> {
    let text = fs::read_to_string(project_file).ok()?;
    let dir = project_file.parent().unwrap_or(Path::new("/"));
    parse(&text, dir)
}

fn text_of(node: Node) -> String {
    node.children().filter_map(|child| child.text()).collect::<String>().trim().to_owned()
}

/// Value of an item metadata, written as attribute or as child element.
fn metadata(item: Node, name: &str) -> Option<String> {
    item.attribute(name)
        .map(str::to_owned)
        .or_else(|| item.children().find(|child| child.has_tag_name(name)).map(text_of))
}

/// Turns `..\Dominio\Dominio.csproj` into a path from `dir`.
pub fn resolve(dir: &Path, include: &str) -> PathBuf {
    let mut path = dir.to_path_buf();
    for part in include.replace('\\', "/").split('/') {
        match part {
            "" | "." => {}
            ".." => {
                path.pop();
            }
            name => path.push(name),
        }
    }
    path
}

pub fn parse(text: &str, dir: &Path) -> Option<Dependencies> {
    let document = Document::parse(text.trim_start_matches('\u{feff}')).ok()?;
    let root = document.root_element();
    if !root.has_tag_name("Project") {
        return None;
    }
    let sdk = root.attribute("Sdk").unwrap_or("");
    let property =
        |name: &str| root.descendants().find(|node| node.has_tag_name(name)).map(text_of);
    let monikers: Vec<String> = match (property("TargetFrameworks"), property("TargetFramework")) {
        (Some(many), _) if !many.is_empty() => {
            many.split(';').map(str::trim).filter(|m| !m.is_empty()).map(str::to_owned).collect()
        }
        (_, Some(one)) if !one.is_empty() => vec![one],
        _ => vec![String::new()],
    };

    let mut frameworks = vec!["Microsoft.NETCore.App".to_owned()];
    if sdk.eq_ignore_ascii_case("Microsoft.NET.Sdk.Web") {
        frameworks.push("Microsoft.AspNetCore.App".to_owned());
    }
    let mut packages = Vec::new();
    let mut projects = Vec::new();
    let mut assemblies = Vec::new();
    let items = root
        .descendants()
        .filter(|node| node.parent().is_some_and(|group| group.has_tag_name("ItemGroup")));
    for item in items {
        let Some(include) = item.attribute("Include") else { continue };
        match item.tag_name().name() {
            "PackageReference" => packages.push(PackageDep {
                id: include.to_owned(),
                requested: metadata(item, "Version").unwrap_or_default(),
                resolved: None,
                transitive: Vec::new(),
                flags: Vec::new(),
                private_assets: metadata(item, "PrivateAssets"),
            }),
            "ProjectReference" => {
                let path = resolve(dir, include);
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                projects.push(ProjectDep {
                    include: include.replace('\\', "/"),
                    exists: path.is_file(),
                    path,
                    name,
                });
            }
            "Reference" => assemblies.push(AssemblyDep {
                include: include.to_owned(),
                path: metadata(item, "HintPath").map(|hint| resolve(dir, &hint)),
            }),
            "FrameworkReference" if !frameworks.iter().any(|f| f == include) => {
                frameworks.push(include.to_owned());
            }
            _ => {}
        }
    }
    packages.sort_by_key(|package| package.id.to_lowercase());
    projects.sort_by_key(|project| project.name.to_lowercase());
    let frameworks = monikers
        .into_iter()
        .map(|moniker| FrameworkDeps {
            moniker,
            frameworks: frameworks.clone(),
            packages: packages.clone(),
            projects: projects.clone(),
            analyzers: Vec::new(),
            assemblies: assemblies.clone(),
        })
        .collect();
    Some(Dependencies { frameworks, problems: Vec::new(), restored: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup>
    <ProjectReference Include="..\Dominio\Dominio.csproj" />
    <PackageReference Include="Serilog" Version="4.*" PrivateAssets="all" />
    <PackageReference Include="Dapper"><Version>2.1.0</Version></PackageReference>
    <Reference Include="Lib"><HintPath>libs\Lib.dll</HintPath></Reference>
    <FrameworkReference Include="Microsoft.WindowsDesktop.App" />
  </ItemGroup>
</Project>"#;

    #[test]
    fn reads_every_kind_of_reference() {
        let deps = parse(APP, Path::new("/loja/Api")).unwrap();
        assert!(!deps.restored);
        let net = &deps.frameworks[0];
        assert_eq!(net.moniker, "net10.0");
        assert_eq!(
            net.frameworks,
            ["Microsoft.NETCore.App", "Microsoft.AspNetCore.App", "Microsoft.WindowsDesktop.App"]
        );
        let ids: Vec<(&str, &str)> =
            net.packages.iter().map(|p| (p.id.as_str(), p.requested.as_str())).collect();
        assert_eq!(ids, [("Dapper", "2.1.0"), ("Serilog", "4.*")]);
        assert_eq!(net.packages[1].private_assets.as_deref(), Some("all"));
        assert_eq!(net.projects[0].name, "Dominio");
        assert_eq!(net.projects[0].path, Path::new("/loja/Dominio/Dominio.csproj"));
        assert!(!net.projects[0].exists);
        assert_eq!(net.assemblies[0].path.as_deref(), Some(Path::new("/loja/Api/libs/Lib.dll")));
    }

    #[test]
    fn multi_target_gives_one_group_per_framework() {
        let text = r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup>
            <TargetFrameworks>net10.0;net8.0</TargetFrameworks></PropertyGroup></Project>"#;
        let deps = parse(text, Path::new("/x")).unwrap();
        let monikers: Vec<&str> = deps.frameworks.iter().map(|f| f.moniker.as_str()).collect();
        assert_eq!(monikers, ["net10.0", "net8.0"]);
    }

    #[test]
    fn not_a_project_gives_none() {
        assert!(parse("<Solution />", Path::new("/x")).is_none());
        assert!(parse("<", Path::new("/x")).is_none());
    }
}
