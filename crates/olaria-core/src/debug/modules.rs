//! "Módulos": the assemblies the program loaded.

use std::path::{Path, PathBuf};

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    id: String,
    pub name: String,
    pub path: PathBuf,
    /// Whether the debugger found its symbols: only code with them can be debugged.
    pub has_symbols: bool,
}

impl Module {
    /// Code of the user: built here, with symbols, and not part of .NET.
    pub fn is_mine(&self) -> bool {
        let is_framework = self.path.components().any(|part| part.as_os_str() == "shared");
        self.has_symbols && !is_framework
    }

    pub fn matches(&self, search: &str) -> bool {
        let search = search.trim().to_lowercase();
        self.name.to_lowercase().contains(&search)
            || self.path.to_string_lossy().to_lowercase().contains(&search)
    }
}

/// Takes in a `module` event of the debugger.
pub fn apply(modules: &mut Vec<Module>, event: &Value) {
    let body = &event["module"];
    let text = |key: &str| body[key].as_str().unwrap_or_default().to_owned();
    // The ID may be a number.
    let id = body["id"].as_str().map_or_else(|| body["id"].to_string(), str::to_owned);
    modules.retain(|module| module.id != id);
    if event["reason"] == "removed" {
        return;
    }
    modules.push(Module {
        id,
        name: text("name"),
        path: text("path").into(),
        has_symbols: text("symbolStatus").to_lowercase().contains("loaded"),
    });
}

/// The version of the file, from the resources of the assembly.
pub fn version(path: &Path) -> Option<String> {
    version_in(&std::fs::read(path).ok()?)
}

/// Finds `FileVersion` and what follows it, in UTF-16, without reading the rest of the format.
fn version_in(bytes: &[u8]) -> Option<String> {
    let key: Vec<u8> = "FileVersion".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let at = bytes.windows(key.len()).position(|window| window == key)?;
    let (units, _) = bytes.get(at + key.len()..)?.as_chunks::<2>();
    let units = units.iter().map(|pair| u16::from_le_bytes(*pair));
    // Zeros end the key and align the value.
    let value: Vec<u16> =
        units.take(64).skip_while(|unit| *unit == 0).take_while(|unit| *unit != 0).collect();
    let text = String::from_utf16(&value).ok()?;
    // Some builds add the commit after the number.
    let number = text.split([' ', '+', '-']).next().unwrap_or_default();
    (!number.is_empty()).then(|| number.to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn follows_what_the_program_loads() {
        let event = |reason: &str, id: &str, path: &str, status: &str| {
            let name = path.rsplit('/').next();
            json!({"reason": reason,
                "module": {"id": id, "name": name, "path": path, "symbolStatus": status}})
        };
        let mut modules = Vec::new();
        let core = "/usr/lib/dotnet/shared/Microsoft.NETCore.App/10.0.0/System.Linq.dll";
        apply(&mut modules, &event("new", "a", core, "Symbols not found."));
        apply(&mut modules, &event("new", "b", "/loja/bin/Loja.dll", "Symbols not found."));
        apply(&mut modules, &event("changed", "b", "/loja/bin/Loja.dll", "Symbols loaded."));
        let mine: Vec<_> = modules.iter().map(|it| (it.name.as_str(), it.is_mine())).collect();
        assert_eq!(mine, [("System.Linq.dll", false), ("Loja.dll", true)]);
        assert!(modules[1].matches("LOJA") && !modules[0].matches("loja"));
        apply(&mut modules, &event("removed", "a", "", ""));
        assert_eq!(modules.len(), 1);
    }

    #[test]
    fn reads_the_version_of_the_file() {
        let text = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
        let bytes = [vec![1, 2, 3], text("FileVersion\0\0"), text("10.0.16+abc\0")].concat();
        assert_eq!(version_in(&bytes).as_deref(), Some("10.0.16"));
        assert_eq!(version_in(b"nada"), None);
        assert_eq!(version(Path::new("/nao/existe")), None);
    }
}
