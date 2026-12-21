//! Package sources: the `nuget.config` files that apply to a folder, nearest first, then the
//! user's. Changes go through `dotnet nuget`, which keeps the file's format.

use std::{
    fs,
    path::{Path, PathBuf},
};

use roxmltree::{Document, Node};

use crate::dotnet::{Dotnet, DotnetError};

pub const NUGET_ORG: &str = "https://api.nuget.org/v3/index.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageSource {
    pub name: String,
    pub url: String,
    pub enabled: bool,
    /// The `nuget.config` that declares it.
    pub origin: PathBuf,
}

/// The user's `NuGet.Config`.
pub fn user_config(home: &Path) -> PathBuf {
    home.join(".nuget/NuGet/NuGet.Config")
}

/// `nuget.config` files of `dir` and above (nearest first), then the user's, as NuGet reads them.
pub fn config_files(dir: &Path, home: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = dir
        .ancestors()
        .filter_map(|dir| {
            let entries = fs::read_dir(dir).ok()?;
            entries.flatten().map(|entry| entry.path()).find(|path| {
                path.is_file()
                    && path
                        .file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case("nuget.config"))
            })
        })
        .collect();
    let user = user_config(home);
    if user.is_file() && !files.contains(&user) {
        files.push(user);
    }
    files
}

fn section<'a, 'input>(document: &'a Document<'input>, name: &str) -> Option<Node<'a, 'input>> {
    document.root_element().children().find(|n| n.is_element() && n.tag_name().name() == name)
}

/// The sources one file declares and the keys it disables. `<clear />` ends the walk upwards.
fn read_file(file: &Path) -> (Vec<PackageSource>, Vec<String>, bool) {
    let Ok(text) = fs::read_to_string(file) else { return (Vec::new(), Vec::new(), false) };
    let Ok(document) = Document::parse(text.trim_start_matches('\u{feff}')) else {
        return (Vec::new(), Vec::new(), false);
    };
    let mut sources = Vec::new();
    let mut cleared = false;
    if let Some(list) = section(&document, "packageSources") {
        for node in list.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "clear" => {
                    cleared = true;
                    sources.clear();
                }
                "add" => {
                    let (Some(name), Some(url)) = (node.attribute("key"), node.attribute("value"))
                    else {
                        continue;
                    };
                    sources.push(PackageSource {
                        name: name.to_owned(),
                        url: url.to_owned(),
                        enabled: true,
                        origin: file.to_path_buf(),
                    });
                }
                _ => {}
            }
        }
    }
    let disabled = section(&document, "disabledPackageSources")
        .into_iter()
        .flat_map(|list| list.children().filter(Node::is_element))
        .filter(|n| n.tag_name().name() == "add" && n.attribute("value") == Some("true"))
        .filter_map(|n| n.attribute("key").map(str::to_owned))
        .collect();
    (sources, disabled, cleared)
}

/// The sources that apply to `dir`: the nearest file's first; a name declared twice keeps the
/// nearest. Without any file, nuget.org.
pub fn read_sources(dir: &Path, home: &Path) -> Vec<PackageSource> {
    let mut sources: Vec<PackageSource> = Vec::new();
    let mut disabled: Vec<String> = Vec::new();
    let mut any = false;
    for file in config_files(dir, home) {
        any = true;
        let (found, off, cleared) = read_file(&file);
        for source in found {
            if !sources.iter().any(|known| known.name.eq_ignore_ascii_case(&source.name)) {
                sources.push(source);
            }
        }
        disabled.extend(off);
        if cleared {
            break;
        }
    }
    if !any {
        sources.push(PackageSource {
            name: "nuget.org".into(),
            url: NUGET_ORG.into(),
            enabled: true,
            origin: user_config(home),
        });
    }
    for source in &mut sources {
        source.enabled = !disabled.iter().any(|name| name.eq_ignore_ascii_case(&source.name));
    }
    sources
}

/// What the "Fontes de pacotes" page asks `dotnet nuget` to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceChange {
    Add { name: String, url: String },
    Remove { name: String },
    Enable { name: String },
    Disable { name: String },
}

impl SourceChange {
    pub fn arguments(&self, config: &Path) -> Vec<String> {
        let mut arguments: Vec<String> = match self {
            Self::Add { name, url } => vec![
                "nuget".into(),
                "add".into(),
                "source".into(),
                url.clone(),
                "--name".into(),
                name.clone(),
            ],
            Self::Remove { name } => {
                vec!["nuget".into(), "remove".into(), "source".into(), name.clone()]
            }
            Self::Enable { name } => {
                vec!["nuget".into(), "enable".into(), "source".into(), name.clone()]
            }
            Self::Disable { name } => {
                vec!["nuget".into(), "disable".into(), "source".into(), name.clone()]
            }
        };
        arguments.extend(["--configfile".into(), config.to_string_lossy().into_owned()]);
        arguments
    }
}

/// Applies `change` to `config`, which is created first when missing.
pub fn change_source(
    dotnet: &Dotnet,
    config: &Path,
    change: &SourceChange,
) -> Result<(), DotnetError> {
    if !config.is_file() {
        if let Some(dir) = config.parent() {
            fs::create_dir_all(dir)
                .map_err(|e| DotnetError::Failed { code: -1, output: e.to_string() })?;
        }
        let empty = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<configuration>\n  <packageSources>\n  </packageSources>\n</configuration>\n";
        fs::write(config, empty)
            .map_err(|e| DotnetError::Failed { code: -1, output: e.to_string() })?;
    }
    let arguments = change.arguments(config);
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    dotnet.capture(&arguments, config.parent().unwrap_or(config)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_file_wins_and_disabled_sources_are_marked() {
        let dir = tempfile::tempdir().unwrap();
        let (home, solution) = (dir.path().join("home"), dir.path().join("home/projetos/Loja"));
        fs::create_dir_all(&solution).unwrap();
        fs::create_dir_all(home.join(".nuget/NuGet")).unwrap();
        fs::write(
            user_config(&home),
            "<configuration><packageSources><add key=\"nuget.org\" value=\"https://api.nuget.org/v3/index.json\" /><add key=\"Empresa\" value=\"https://velho\" /></packageSources>\
             <disabledPackageSources><add key=\"nuget.org\" value=\"true\" /></disabledPackageSources></configuration>",
        )
        .unwrap();
        fs::write(
            solution.join("NuGet.config"),
            "<configuration><packageSources><add key=\"Empresa\" value=\"https://pacotes.empresa/v3/index.json\" /></packageSources></configuration>",
        )
        .unwrap();
        let sources = read_sources(&solution, &home);
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].name, "Empresa");
        assert_eq!(sources[0].url, "https://pacotes.empresa/v3/index.json");
        assert_eq!(sources[0].origin, solution.join("NuGet.config"));
        assert!(sources[0].enabled);
        assert_eq!(sources[1].origin, user_config(&home));
        assert!(!sources[1].enabled);

        fs::write(solution.join("NuGet.config"), "<configuration><packageSources><clear /><add key=\"Só\" value=\"https://so\" /></packageSources></configuration>").unwrap();
        let sources = read_sources(&solution, &home);
        assert_eq!(sources.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Só"]);
    }

    #[test]
    fn without_files_nuget_org_is_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let sources = read_sources(dir.path(), dir.path());
        assert_eq!(sources[0].url, NUGET_ORG);
        let change = SourceChange::Add { name: "E".into(), url: "https://e".into() };
        assert_eq!(
            change.arguments(Path::new("/c/nuget.config")).join(" "),
            "nuget add source https://e --name E --configfile /c/nuget.config"
        );
    }
}
