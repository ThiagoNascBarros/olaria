//! The schemas the Olaria knows, embedded so that they work without network, and which file uses
//! which.

use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, OnceLock},
};

use super::schema::Schema;

/// An embedded schema.
#[derive(Debug)]
pub struct Entry {
    /// What the schema bar shows, as "appsettings.json".
    pub name: &'static str,
    /// Where it came from, shown next to the name.
    pub source: &'static str,
    /// The last part of its address, to recognize a `$schema` that points to it.
    pub file: &'static str,
    matches: fn(&str, &str) -> bool,
    text: &'static str,
}

macro_rules! entry {
    ($name:literal, $source:literal, $file:literal, $matches:expr) => {
        Entry {
            name: $name,
            source: $source,
            file: $file,
            matches: $matches,
            text: include_str!(concat!("../../../schemas/", $file)),
        }
    };
}

fn is_yaml(name: &str) -> bool {
    name.ends_with(".yml") || name.ends_with(".yaml")
}

static ENTRIES: [Entry; 11] = [
    entry!("appsettings.json", "SchemaStore", "appsettings.json", |name, _| {
        name.starts_with("appsettings") && name.ends_with(".json")
    }),
    entry!("launchSettings.json", "SchemaStore", "launchsettings.json", |name, _| {
        name == "launchsettings.json"
    }),
    entry!("global.json", "SchemaStore", "global.json", |name, _| name == "global.json"),
    entry!("package.json", "SchemaStore", "package.json", |name, _| name == "package.json"),
    entry!("tsconfig.json", "SchemaStore", "tsconfig.json", |name, _| {
        name.starts_with("tsconfig") && name.ends_with(".json")
    }),
    entry!("dotnet-tools.json", "SchemaStore", "dotnet-tools.json", |name, _| {
        name == "dotnet-tools.json"
    }),
    entry!("libman.json", "SchemaStore", "libman.json", |name, _| name == "libman.json"),
    entry!("GitHub Actions", "SchemaStore", "github-workflow.json", |name, path| {
        is_yaml(name) && path.contains("/.github/workflows/")
    }),
    entry!("Dependabot", "SchemaStore", "dependabot-2.0.json", |name, path| {
        is_yaml(name) && name.starts_with("dependabot") && path.contains("/.github/")
    }),
    entry!("Docker Compose", "Compose Spec", "compose-spec.json", |name, _| {
        is_yaml(name) && (name.starts_with("docker-compose") || name.starts_with("compose"))
    }),
    entry!("GitLab CI", "GitLab", "gitlab-ci.json", |name, _| {
        is_yaml(name) && name.ends_with("gitlab-ci.yml")
    }),
];

pub fn entries() -> &'static [Entry] {
    &ENTRIES
}

/// The schema of a file by its name, as Visual Studio does with the SchemaStore catalog.
pub fn for_file(path: &Path) -> Option<&'static Entry> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    let full = path.to_string_lossy().replace('\\', "/");
    ENTRIES.iter().find(|entry| (entry.matches)(&name, &full))
}

/// The embedded schema a `$schema` address points to, as
/// `https://json.schemastore.org/appsettings.json`.
pub fn for_reference(reference: &str) -> Option<&'static Entry> {
    let last = reference.trim_end_matches('#').rsplit('/').next()?.to_lowercase();
    ENTRIES.iter().find(|entry| entry.file == last)
}

pub fn by_name(name: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|entry| entry.name == name)
}

impl Entry {
    /// The schema, read once and kept.
    pub fn schema(&'static self) -> Arc<Schema> {
        static LOADED: OnceLock<Mutex<HashMap<&'static str, Arc<Schema>>>> = OnceLock::new();
        let loaded = LOADED.get_or_init(Default::default);
        let mut loaded = loaded.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        loaded
            .entry(self.file)
            .or_insert_with(|| {
                Arc::new(
                    Schema::parse(self.text)
                        .unwrap_or_else(|| Schema::new(serde_json::Value::Bool(true))),
                )
            })
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::data::{Segment, json};

    #[test]
    fn files_get_their_schemas() {
        let name = |path: &str| for_file(Path::new(path)).map(|entry| entry.name);
        assert_eq!(name("/src/Api/appsettings.Development.json"), Some("appsettings.json"));
        assert_eq!(name("/src/Api/Properties/launchSettings.json"), Some("launchSettings.json"));
        assert_eq!(name("/repo/.github/workflows/ci.yml"), Some("GitHub Actions"));
        assert_eq!(name("/repo/docker-compose.override.yml"), Some("Docker Compose"));
        assert_eq!(name("/repo/dados.json"), None);
        let reference =
            for_reference("https://json.schemastore.org/global.json").map(|entry| entry.name);
        assert_eq!(reference, Some("global.json"));
    }

    #[test]
    fn every_embedded_schema_reads() {
        for entry in entries() {
            let text = serde_json::from_str::<serde_json::Value>(entry.text);
            assert!(text.is_ok(), "{}", entry.name);
        }
    }

    #[test]
    fn appsettings_completes_logging_levels_and_accepts_user_sections() {
        let schema = for_file(Path::new("appsettings.json")).unwrap().schema();
        let keys: Vec<_> =
            schema.properties(&[], &[], true).into_iter().map(|item| item.label).collect();
        assert!(keys.contains(&"Logging".to_owned()), "{keys:?}");
        let path = [Segment::Key("Logging".into())];
        let keys: Vec<_> =
            schema.properties(&path, &[], true).into_iter().map(|item| item.label).collect();
        assert!(keys.contains(&"LogLevel".to_owned()), "{keys:?}");
        let path = [
            Segment::Key("Logging".into()),
            Segment::Key("LogLevel".into()),
            Segment::Key("Default".into()),
        ];
        let values: Vec<_> =
            schema.values(&path, true).into_iter().map(|item| item.label).collect();
        assert!(values.contains(&"Warning".to_owned()), "{values:?}");
        let text =
            r#"{ "Logging": { "LogLevel": { "Default": "Information" } }, "Loja": { "Taxa": 3 } }"#;
        let (root, _) = json::parse(text, true);
        assert!(schema.validate(&root.unwrap()).is_empty());
    }

    #[test]
    fn launch_settings_warns_on_an_unknown_command() {
        let schema = for_file(Path::new("launchSettings.json")).unwrap().schema();
        let text = r#"{ "profiles": { "Api": { "commandName": "Rodar" } } }"#;
        let (root, _) = json::parse(text, true);
        let problems = schema.validate(&root.unwrap());
        assert!(
            problems.iter().any(|problem| &text[problem.range.clone()] == "\"Rodar\""),
            "{problems:?}"
        );
    }
}
