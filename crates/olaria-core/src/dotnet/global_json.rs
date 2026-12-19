//! The SDK a solution uses: the installed ones and the `global.json` that pins one.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value as Json};

use super::{Dotnet, DotnetError, templates::manifest::lenient};
use crate::support::fs::write_atomic;

pub const FILE: &str = "global.json";
/// What Visual Studio writes for a new pin: any newer patch or feature band of the same version.
pub const ROLL_FORWARD: &str = "latestFeature";
pub const DOWNLOAD: &str = "https://dotnet.microsoft.com/download/dotnet";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledSdk {
    pub version: String,
    pub path: PathBuf,
}

/// `dotnet --list-sdks`: `10.0.116 [/usr/lib/dotnet/sdk]`, one per line.
pub fn parse_sdks(text: &str) -> Vec<InstalledSdk> {
    text.lines()
        .filter_map(|line| {
            let (version, rest) = line.trim().split_once(' ')?;
            let path = rest.trim().trim_start_matches('[').trim_end_matches(']');
            Some(InstalledSdk { version: version.to_owned(), path: PathBuf::from(path) })
        })
        .collect()
}

pub fn list_sdks(dotnet: &Dotnet, cwd: &Path) -> Result<Vec<InstalledSdk>, DotnetError> {
    Ok(parse_sdks(&dotnet.capture(&["--list-sdks"], cwd)?))
}

/// A `global.json` that pins an SDK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalJson {
    pub path: PathBuf,
    /// `sdk.version`, `None` when the file has no `sdk` section.
    pub version: Option<String>,
    pub roll_forward: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum GlobalJsonError {
    #[error("Não foi possível ler {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("{} não é um JSON válido: {message}", path.display())]
    Invalid { path: PathBuf, message: String },
    #[error("Não foi possível gravar {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
}

fn read_object(file: &Path) -> Result<Map<String, Json>, GlobalJsonError> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(source) => return Err(GlobalJsonError::Read { path: file.to_path_buf(), source }),
    };
    let invalid = |message: String| GlobalJsonError::Invalid { path: file.to_path_buf(), message };
    match serde_json::from_str::<Json>(&lenient(text.trim_start_matches('\u{feff}'))) {
        Ok(Json::Object(object)) => Ok(object),
        Ok(_) => Err(invalid("o conteúdo não é um objeto".into())),
        Err(error) => Err(invalid(error.to_string())),
    }
}

fn write_object(file: &Path, object: &Map<String, Json>) -> Result<(), GlobalJsonError> {
    let mut text = serde_json::to_string_pretty(object).unwrap_or_default();
    text.push('\n');
    write_atomic(file, text.as_bytes())
        .map_err(|source| GlobalJsonError::Write { path: file.to_path_buf(), source })
}

impl GlobalJson {
    /// The nearest `global.json` from `dir` up, as the `dotnet` command looks for it.
    pub fn find(dir: &Path) -> Option<Self> {
        let path = dir.ancestors().map(|dir| dir.join(FILE)).find(|file| file.is_file())?;
        let object = read_object(&path).unwrap_or_default();
        let sdk = object.get("sdk");
        let text =
            |key: &str| sdk.and_then(|sdk| sdk.get(key)).and_then(Json::as_str).map(str::to_owned);
        Some(Self { version: text("version"), roll_forward: text("rollForward"), path })
    }
}

/// Pins `version` in `dir/global.json`, keeping the other keys of the file.
pub fn pin(dir: &Path, version: &str) -> Result<PathBuf, GlobalJsonError> {
    let file = dir.join(FILE);
    let mut object = read_object(&file)?;
    let sdk = object.entry("sdk").or_insert_with(|| Json::Object(Map::new()));
    if !sdk.is_object() {
        *sdk = Json::Object(Map::new());
    }
    if let Json::Object(sdk) = sdk {
        sdk.insert("version".into(), Json::String(version.to_owned()));
        sdk.insert("rollForward".into(), Json::String(ROLL_FORWARD.into()));
    }
    write_object(&file, &object)?;
    Ok(file)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unpinned {
    /// The `sdk` section is gone; other keys stay.
    Removed,
    /// Without `sdk` the file would be empty: nothing was written, the caller asks first.
    WouldBeEmpty,
    /// No `sdk` section to remove.
    NotPinned,
}

/// "Usar o mais novo instalado": takes the `sdk` section out of `file`.
pub fn unpin(file: &Path) -> Result<Unpinned, GlobalJsonError> {
    let mut object = read_object(file)?;
    if object.shift_remove("sdk").is_none() {
        return Ok(Unpinned::NotPinned);
    }
    if object.is_empty() {
        return Ok(Unpinned::WouldBeEmpty);
    }
    write_object(file, &object)?;
    Ok(Unpinned::Removed)
}

/// What the SDK picker in the status bar shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SdkChoice {
    pub installed: Vec<InstalledSdk>,
    pub pinned: Option<GlobalJson>,
    /// `dotnet --version` in the solution folder; `None` when the pinned SDK is not installed.
    pub effective: Option<String>,
}

impl SdkChoice {
    /// Reads the installed SDKs and the one that applies to `dir`. Runs `dotnet`: call it off the
    /// UI thread.
    pub fn read(dotnet: &Dotnet, dir: &Path) -> Self {
        Self {
            installed: list_sdks(dotnet, dir).unwrap_or_default(),
            pinned: GlobalJson::find(dir),
            effective: dotnet.sdk_version(dir).ok().map(|version| version.full),
        }
    }

    /// The version `global.json` pins when no installed SDK satisfies it.
    pub fn missing(&self) -> Option<&str> {
        match self.effective {
            Some(_) => None,
            None => self.pinned.as_ref()?.version.as_deref(),
        }
    }

    /// The `sdk` section pins a version.
    pub fn is_pinned(&self) -> bool {
        self.pinned.as_ref().is_some_and(|pinned| pinned.version.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_installed_sdks() {
        let text = "8.0.404 [/usr/share/dotnet/sdk]\n10.0.116 [/usr/lib/dotnet/sdk]\n";
        let sdks = parse_sdks(text);
        assert_eq!(sdks.len(), 2);
        assert_eq!(sdks[1].version, "10.0.116");
        assert_eq!(sdks[1].path, Path::new("/usr/lib/dotnet/sdk"));
    }

    #[test]
    fn pins_keeping_the_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE);
        fs::write(&file, "{\n  // comentário\n  \"msbuild-sdks\": { \"Meu.Sdk\": \"1.0.0\" },\n  \"test\": { \"runner\": \"Microsoft.Testing.Platform\" }\n}\n").unwrap();
        pin(dir.path(), "10.0.116").unwrap();
        let found = GlobalJson::find(&dir.path().join("src/Loja")).unwrap();
        assert_eq!(found.version.as_deref(), Some("10.0.116"));
        assert_eq!(found.roll_forward.as_deref(), Some(ROLL_FORWARD));
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"Meu.Sdk\": \"1.0.0\""), "{text}");
        assert!(text.contains("Microsoft.Testing.Platform"), "{text}");

        assert_eq!(unpin(&file).unwrap(), Unpinned::Removed);
        assert_eq!(GlobalJson::find(dir.path()).unwrap().version, None);
        assert_eq!(unpin(&file).unwrap(), Unpinned::NotPinned);
    }

    #[test]
    fn unpinning_the_only_key_asks_first() {
        let dir = tempfile::tempdir().unwrap();
        let file = pin(dir.path(), "10.0.100").unwrap();
        assert_eq!(unpin(&file).unwrap(), Unpinned::WouldBeEmpty);
        assert!(file.exists());
    }

    #[test]
    fn a_pin_without_an_effective_sdk_is_missing() {
        let pinned = GlobalJson {
            path: PathBuf::from("/s/global.json"),
            version: Some("9.0.100".into()),
            roll_forward: None,
        };
        let mut choice = SdkChoice { pinned: Some(pinned), ..SdkChoice::default() };
        assert_eq!(choice.missing(), Some("9.0.100"));
        assert!(choice.is_pinned());
        choice.effective = Some("9.0.100".into());
        assert_eq!(choice.missing(), None);
        assert_eq!(SdkChoice::default().missing(), None);
    }
}
