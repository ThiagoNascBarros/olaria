//! The profiles of `Properties/launchSettings.json`, edited without losing keys Olaria does not
//! know (order and unknown fields stay; formatting becomes the two-space one Visual Studio uses).

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value};
use thiserror::Error;

use crate::support::fs::write_atomic;

#[derive(Debug, Error)]
pub enum LaunchError {
    #[error("O launchSettings.json não é um JSON válido: {0}")]
    Json(String),
    #[error("Já existe o perfil {0}.")]
    Exists(String),
    #[error("O nome do perfil não pode ficar vazio.")]
    EmptyName,
    #[error("Não foi possível ler ou gravar {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
}

/// The fields the profiles screen edits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    /// `Project`, `Executable`, `IISExpress`...
    pub command_name: String,
    pub executable_path: String,
    pub command_line_args: String,
    pub working_directory: String,
    pub environment: Vec<(String, String)>,
    pub application_url: String,
    pub launch_browser: bool,
    pub launch_url: String,
}

pub fn settings_file(project: &Path) -> PathBuf {
    project.parent().unwrap_or(project).join("Properties/launchSettings.json")
}

fn read_json(file: &Path) -> Result<Value, LaunchError> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Value::Null),
        Err(source) => return Err(LaunchError::Io { path: file.to_path_buf(), source }),
    };
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| LaunchError::Json(error.to_string()))
}

fn text(profile: &Value, key: &str) -> String {
    profile[key].as_str().unwrap_or_default().to_owned()
}

fn profile_of(name: &str, value: &Value) -> Profile {
    let environment = value["environmentVariables"].as_object().into_iter().flatten();
    Profile {
        name: name.to_owned(),
        command_name: text(value, "commandName"),
        executable_path: text(value, "executablePath"),
        command_line_args: text(value, "commandLineArgs"),
        working_directory: text(value, "workingDirectory"),
        environment: environment
            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned()))
            .collect(),
        application_url: text(value, "applicationUrl"),
        launch_browser: value["launchBrowser"].as_bool().unwrap_or(false),
        launch_url: text(value, "launchUrl"),
    }
}

/// Every profile, in file order.
pub fn read_profiles(project: &Path) -> Result<Vec<Profile>, LaunchError> {
    let json = read_json(&settings_file(project))?;
    let profiles = json["profiles"].as_object().into_iter().flatten();
    Ok(profiles.map(|(name, value)| profile_of(name, value)).collect())
}

/// Writes a known field: an empty text (or `false`) removes the key.
fn put(object: &mut Map<String, Value>, key: &str, value: Value) {
    let empty = matches!(&value, Value::String(s) if s.is_empty())
        || value == Value::Bool(false)
        || matches!(&value, Value::Object(o) if o.is_empty());
    if empty {
        object.shift_remove(key);
    } else {
        object.insert(key.to_owned(), value);
    }
}

fn apply_profile(object: &mut Map<String, Value>, profile: &Profile) {
    put(object, "commandName", Value::String(profile.command_name.clone()));
    put(object, "executablePath", Value::String(profile.executable_path.clone()));
    put(object, "commandLineArgs", Value::String(profile.command_line_args.clone()));
    put(object, "workingDirectory", Value::String(profile.working_directory.clone()));
    put(object, "launchBrowser", Value::Bool(profile.launch_browser));
    put(object, "launchUrl", Value::String(profile.launch_url.clone()));
    put(object, "applicationUrl", Value::String(profile.application_url.clone()));
    let environment: Map<String, Value> = profile
        .environment
        .iter()
        .filter(|(name, _)| !name.trim().is_empty())
        .map(|(name, value)| (name.clone(), Value::String(value.clone())))
        .collect();
    put(object, "environmentVariables", Value::Object(environment));
}

fn write(file: &Path, json: &Value) -> Result<(), LaunchError> {
    let io_error = |source| LaunchError::Io { path: file.to_path_buf(), source };
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(io_error)?;
    }
    let text = serde_json::to_string_pretty(json).unwrap_or_default();
    write_atomic(file, format!("{text}\n").as_bytes()).map_err(io_error)
}

/// Saves `profile`, which was called `old_name` (`None` for a new one), in the same place.
pub fn save_profile(
    project: &Path,
    old_name: Option<&str>,
    profile: &Profile,
) -> Result<(), LaunchError> {
    let name = profile.name.trim();
    if name.is_empty() {
        return Err(LaunchError::EmptyName);
    }
    let file = settings_file(project);
    let mut json = read_json(&file)?;
    if !json.is_object() {
        json = Value::Object(Map::new());
    }
    let root = json.as_object_mut().into_iter().next();
    let Some(root) = root else { return Ok(()) };
    let profiles = root.entry("profiles").or_insert_with(|| Value::Object(Map::new()));
    if !profiles.is_object() {
        *profiles = Value::Object(Map::new());
    }
    let Some(profiles) = profiles.as_object_mut() else { return Ok(()) };
    if old_name != Some(name) && profiles.contains_key(name) {
        return Err(LaunchError::Exists(name.to_owned()));
    }
    // Rebuild the map so a renamed profile keeps its position.
    let mut rebuilt = Map::new();
    let mut placed = false;
    for (key, value) in std::mem::take(profiles) {
        if Some(key.as_str()) == old_name {
            let mut object = value.as_object().cloned().unwrap_or_default();
            apply_profile(&mut object, profile);
            rebuilt.insert(name.to_owned(), Value::Object(object));
            placed = true;
        } else {
            rebuilt.insert(key, value);
        }
    }
    if !placed {
        let mut object = Map::new();
        apply_profile(&mut object, profile);
        rebuilt.insert(name.to_owned(), Value::Object(object));
    }
    *profiles = rebuilt;
    write(&file, &json)
}

pub fn remove_profile(project: &Path, name: &str) -> Result<(), LaunchError> {
    let file = settings_file(project);
    let mut json = read_json(&file)?;
    let removed = json["profiles"].as_object_mut().and_then(|profiles| profiles.shift_remove(name));
    match removed {
        Some(_) => write(&file, &json),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &str = r#"{
  "$schema": "https://json.schemastore.org/launchsettings.json",
  "profiles": {
    "http": {
      "commandName": "Project",
      "dotnetRunMessages": true,
      "launchBrowser": true,
      "applicationUrl": "http://localhost:5080",
      "environmentVariables": {
        "ASPNETCORE_ENVIRONMENT": "Development"
      }
    },
    "https": {
      "commandName": "Project",
      "applicationUrl": "https://localhost:7080"
    }
  }
}
"#;

    fn project() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().join("Loja.Api.csproj");
        (folder, project)
    }

    #[test]
    fn reads_the_profiles_in_order() {
        let (_folder, project) = project();
        assert!(read_profiles(&project).unwrap().is_empty());
        fs::create_dir_all(settings_file(&project).parent().unwrap()).unwrap();
        fs::write(settings_file(&project), SETTINGS).unwrap();
        let profiles = read_profiles(&project).unwrap();
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].name, "http");
        assert!(profiles[0].launch_browser);
        assert_eq!(
            profiles[0].environment,
            [("ASPNETCORE_ENVIRONMENT".into(), "Development".into())]
        );
    }

    #[test]
    fn renaming_keeps_unknown_keys_and_the_position() {
        let (_folder, project) = project();
        fs::create_dir_all(settings_file(&project).parent().unwrap()).unwrap();
        fs::write(settings_file(&project), SETTINGS).unwrap();
        let mut http = read_profiles(&project).unwrap().remove(0);
        http.name = "local".into();
        http.command_line_args = "--seed".into();
        http.launch_browser = false;
        save_profile(&project, Some("http"), &http).unwrap();
        let text = fs::read_to_string(settings_file(&project)).unwrap();
        let expected = SETTINGS
            .replace("\"http\": {", "\"local\": {")
            .replace("      \"launchBrowser\": true,\n", "")
            .replace(
                "      \"environmentVariables\": {\n        \"ASPNETCORE_ENVIRONMENT\": \"Development\"\n      }\n",
                "      \"environmentVariables\": {\n        \"ASPNETCORE_ENVIRONMENT\": \"Development\"\n      },\n      \"commandLineArgs\": \"--seed\"\n",
            );
        assert_eq!(text, expected);
        let https = read_profiles(&project).unwrap().remove(1);
        let mut copy = https.clone();
        copy.name = "local".into();
        assert!(matches!(
            save_profile(&project, Some("https"), &copy),
            Err(LaunchError::Exists(_))
        ));
    }

    #[test]
    fn new_profiles_create_the_file_and_can_be_removed() {
        let (_folder, project) = project();
        let profile = Profile {
            name: "Loja".into(),
            command_name: "Project".into(),
            environment: vec![("LOJA".into(), "1".into()), (" ".into(), "x".into())],
            ..Profile::default()
        };
        save_profile(&project, None, &profile).unwrap();
        let read = read_profiles(&project).unwrap();
        assert_eq!(read, [Profile { environment: vec![("LOJA".into(), "1".into())], ..profile }]);
        remove_profile(&project, "Loja").unwrap();
        assert!(read_profiles(&project).unwrap().is_empty());
        let empty = Profile::default();
        assert!(matches!(save_profile(&project, None, &empty), Err(LaunchError::EmptyName)));
    }
}
