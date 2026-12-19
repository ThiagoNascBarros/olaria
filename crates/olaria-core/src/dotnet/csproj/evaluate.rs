//! The values MSBuild computes (`dotnet msbuild -getProperty`), with where each one comes from.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::{Csproj, Scope};
use crate::dotnet::{Dotnet, DotnetError};

/// Where an evaluated value comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// Written in the `.csproj`.
    Project,
    /// From a `Directory.Build.props` above the project.
    BuildProps(PathBuf),
    /// From the SDK or another import.
    Sdk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluated {
    pub value: String,
    pub origin: Origin,
}

/// Reads `-getProperty` output: one bare value for one name, JSON for several.
pub fn parse_output(names: &[&str], output: &str) -> HashMap<String, String> {
    let output = output.trim();
    if let [name] = names {
        return HashMap::from([((*name).to_owned(), output.to_owned())]);
    }
    let json: Value = serde_json::from_str(output).unwrap_or_default();
    let properties = json["Properties"].as_object().into_iter().flatten();
    properties
        .map(|(name, value)| (name.clone(), value.as_str().unwrap_or_default().to_owned()))
        .collect()
}

/// The nearest `Directory.Build.props` above the project, as MSBuild finds it.
pub fn build_props(project: &Path) -> Option<PathBuf> {
    project.ancestors().skip(1).map(|dir| dir.join("Directory.Build.props")).find(|f| f.is_file())
}

/// Adds the origin to each value: the project file, the `Directory.Build.props`, or the SDK.
pub fn with_origins(
    values: HashMap<String, String>,
    project: &Csproj,
    props: Option<(&Path, &Csproj)>,
    scope: &Scope,
) -> HashMap<String, Evaluated> {
    values
        .into_iter()
        .map(|(name, value)| {
            let defined = |csproj: &Csproj| {
                csproj.value(&name, scope).is_some() || csproj.value(&name, &Scope::All).is_some()
            };
            let origin = if defined(project) {
                Origin::Project
            } else if let Some((file, _)) = props.filter(|(_, props)| defined(props)) {
                Origin::BuildProps(file.to_path_buf())
            } else {
                Origin::Sdk
            };
            (name, Evaluated { value, origin })
        })
        .collect()
}

/// Asks MSBuild for the values of `names` in a configuration. Slow (a second or more): call it in
/// the background.
pub fn evaluate(
    dotnet: &Dotnet,
    project: &Path,
    names: &[&str],
    configuration: &str,
) -> Result<HashMap<String, Evaluated>, DotnetError> {
    let file = project.to_string_lossy();
    let mut arguments = vec!["msbuild".to_owned(), file.into_owned()];
    arguments.extend(names.iter().map(|name| format!("-getProperty:{name}")));
    arguments.push(format!("-p:Configuration={configuration}"));
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let output = dotnet.capture(&arguments, project.parent().unwrap_or(project))?;
    let values = parse_output(names, &output);
    let csproj = Csproj::read(project).unwrap_or_default();
    let props_file = build_props(project);
    let props = props_file.as_ref().and_then(|f| Some((f.as_path(), Csproj::read(f).ok()?)));
    let scope = Scope::config(configuration, None);
    Ok(with_origins(values, &csproj, props.as_ref().map(|(f, c)| (*f, c)), &scope))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_one_value_or_the_json_of_several() {
        let one = parse_output(&["Nullable"], "enable\n");
        assert_eq!(one["Nullable"], "enable");
        let json = r#"{ "Properties": { "Nullable": "enable", "LangVersion": "" } }"#;
        let several = parse_output(&["Nullable", "LangVersion"], json);
        assert_eq!(several["Nullable"], "enable");
        assert_eq!(several["LangVersion"], "");
        assert!(parse_output(&["A", "B"], "erro").is_empty());
    }

    #[test]
    fn tells_where_each_value_comes_from() {
        let folder = tempfile::tempdir().unwrap();
        let props = folder.path().join("Directory.Build.props");
        std::fs::write(
            &props,
            "<Project><PropertyGroup><LangVersion>preview</LangVersion></PropertyGroup></Project>",
        )
        .unwrap();
        std::fs::create_dir(folder.path().join("Loja")).unwrap();
        let project = folder.path().join("Loja/Loja.csproj");
        assert_eq!(build_props(&project), Some(props.clone()));

        let csproj = Csproj::parse(
            "<Project><PropertyGroup><Nullable>enable</Nullable></PropertyGroup></Project>",
        )
        .unwrap();
        let from_props = Csproj::read(&props).unwrap();
        let values = HashMap::from([
            ("Nullable".to_owned(), "enable".to_owned()),
            ("LangVersion".to_owned(), "preview".to_owned()),
            ("Optimize".to_owned(), "false".to_owned()),
        ]);
        let debug = Scope::config("Debug", None);
        let found = with_origins(values, &csproj, Some((&props, &from_props)), &debug);
        assert_eq!(found["Nullable"].origin, Origin::Project);
        assert_eq!(found["LangVersion"].origin, Origin::BuildProps(props));
        assert_eq!(found["Optimize"].origin, Origin::Sdk);
    }

    #[test]
    #[ignore = "usa o SDK do .NET"]
    fn evaluates_with_the_sdk() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().join("Loja.csproj");
        std::fs::write(&project, "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><TargetFramework>net10.0</TargetFramework><Nullable>enable</Nullable></PropertyGroup></Project>").unwrap();
        let dotnet = Dotnet::locate(folder.path());
        let found = evaluate(&dotnet, &project, &["Nullable", "Optimize", "OutputType"], "Release")
            .unwrap();
        assert_eq!(found["Nullable"].value, "enable");
        assert_eq!(found["Nullable"].origin, Origin::Project);
        assert_eq!(found["Optimize"].value, "true");
        assert_eq!(found["Optimize"].origin, Origin::Sdk);
        assert_eq!(found["OutputType"].value, "Library");
    }
}
