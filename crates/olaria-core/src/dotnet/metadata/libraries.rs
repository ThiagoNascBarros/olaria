//! Which libraries a project compiles against: the ones of its packages, from
//! `obj/project.assets.json`, and the ones of the framework, from the SDK's reference packs.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::dotnet::dependencies::assets;

/// Empty before the first restore. By name, without repeating.
pub fn of_project(project_file: &Path, dotnet_root: Option<&Path>) -> Vec<PathBuf> {
    let text = fs::read_to_string(assets::file_of(project_file)).unwrap_or_default();
    let json: Value = serde_json::from_str(&text).unwrap_or_default();
    let mut found = packages(&json);
    if let Some(root) = dotnet_root {
        found.extend(framework(&json, root));
    }
    found.sort_by_cached_key(|path| (name(path).to_lowercase(), path.clone()));
    found.dedup_by_key(|path| name(path));
    found
}

/// `System.Text.Json`, of `…/System.Text.Json.dll`.
pub fn name(library: &Path) -> String {
    library.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

fn packages(json: &Value) -> Vec<PathBuf> {
    let folders: Vec<&String> =
        json["packageFolders"].as_object().into_iter().flat_map(|it| it.keys()).collect();
    // The packages of the first framework stand for all: a project rarely has more than one, and
    // the libraries are nearly the same.
    let target =
        json["targets"].as_object().and_then(|it| it.iter().find(|(k, _)| !k.contains('/')));
    let libraries = target.and_then(|(_, it)| it.as_object()).into_iter().flatten();
    let mut found = Vec::new();
    for (id, library) in libraries {
        let Some(path) = json["libraries"][id]["path"].as_str() else { continue };
        for file in library["compile"].as_object().into_iter().flat_map(|it| it.keys()) {
            // `_._` says that there is nothing for this framework.
            if !file.ends_with(".dll") || library["type"].as_str() != Some("package") {
                continue;
            }
            let files = folders.iter().map(|it| Path::new(it).join(path).join(file));
            found.extend(files.into_iter().find(|it| it.is_file()));
        }
    }
    found
}

fn framework(json: &Value, dotnet_root: &Path) -> Vec<PathBuf> {
    let frameworks = json["project"]["frameworks"].as_object();
    let Some((alias, framework)) = frameworks.and_then(|it| it.iter().next()) else {
        return Vec::new();
    };
    // `net10.0-android` compiles against the pack of `net10.0`.
    let alias = framework["targetAlias"].as_str().unwrap_or(alias);
    let moniker = alias.split('-').next().unwrap_or(alias);
    let mut found = Vec::new();
    for id in framework["frameworkReferences"].as_object().into_iter().flat_map(|it| it.keys()) {
        let versions = folders(&dotnet_root.join("packs").join(format!("{id}.Ref")));
        let versions = versions.into_iter().map(|it| it.join("ref").join(moniker));
        let Some(pack) = versions.filter(|it| it.is_dir()).max_by_key(|it| version(it)) else {
            continue;
        };
        let files = fs::read_dir(pack).into_iter().flatten().flatten().map(|it| it.path());
        found.extend(files.filter(|it| it.extension().is_some_and(|it| it == "dll")));
    }
    found
}

fn folders(of: &Path) -> Vec<PathBuf> {
    fs::read_dir(of).into_iter().flatten().flatten().map(|it| it.path()).collect()
}

/// The numbers of `packs/X.Ref/10.0.16/ref/net10.0`, for 10.0.16 to come after 10.0.9.
fn version(pack: &Path) -> Vec<u32> {
    let folder = pack.parent().and_then(Path::parent).and_then(Path::file_name);
    let folder = folder.unwrap_or_default().to_string_lossy().into_owned();
    folder.split(['.', '-']).filter_map(|it| it.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_libraries_of_packages_and_of_the_framework() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let packages = root.join("nuget").display().to_string();
        let json = serde_json::json!({
            "targets": {"net10.0": {
                "Humanizer.Core/2.14.1": {
                    "type": "package",
                    "compile": {"lib/net6.0/Humanizer.dll": {"related": ".xml"}},
                },
                "Vazio/1.0.0": {"type": "package", "compile": {"lib/net10.0/_._": {}}},
                "Outro/1.0.0": {"type": "project", "compile": {"bin/placeholder/Outro.dll": {}}},
            }},
            "libraries": {
                "Humanizer.Core/2.14.1": {"path": "humanizer.core/2.14.1"},
                "Vazio/1.0.0": {"path": "vazio/1.0.0"},
            },
            "packageFolders": {packages: {}},
            "project": {"frameworks": {"net10.0": {
                "frameworkReferences": {"Microsoft.NETCore.App": {"privateAssets": "all"}},
            }}},
        });
        write("App/obj/project.assets.json", &json.to_string());
        write("nuget/humanizer.core/2.14.1/lib/net6.0/Humanizer.dll", "");
        let pack = "dotnet/packs/Microsoft.NETCore.App.Ref";
        write(&format!("{pack}/10.0.9/ref/net10.0/Velha.dll"), "");
        write(&format!("{pack}/10.0.16/ref/net10.0/System.Text.Json.dll"), "");
        write(&format!("{pack}/10.0.16/ref/net10.0/System.Text.Json.xml"), "");

        let found = of_project(&root.join("App/App.csproj"), Some(&root.join("dotnet")));
        let names: Vec<_> = found.iter().map(|it| name(it)).collect();
        assert_eq!(names, ["Humanizer", "System.Text.Json"]);
        assert!(of_project(&root.join("Outro/Outro.csproj"), None).is_empty());
    }
}
