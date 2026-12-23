//! C# language server: installation, startup and parameters.

use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::{Value, json};

use crate::dotnet::{
    Dotnet, DotnetError,
    solution::{Solution, SolutionKind},
};

/// Version tested with Olaria. The package only publishes preview versions.
const VERSION: &str = "5.13.0-1.26514.10";
const PACKAGE: &str = "roslyn-language-server";

/// Where the server is installed, for each version.
#[derive(Debug, Clone)]
pub struct RoslynServer {
    dir: PathBuf,
}

impl RoslynServer {
    pub fn new(tools_dir: &Path) -> Self {
        Self { dir: tools_dir.join(format!("roslyn-{VERSION}")) }
    }

    fn program(&self) -> PathBuf {
        self.dir.join(PACKAGE)
    }

    pub fn is_installed(&self) -> bool {
        self.program().is_file()
    }

    /// Downloads the server from NuGet.
    pub fn install(
        &self,
        dotnet: &Dotnet,
        on_line: &(dyn Fn(String) + Sync),
    ) -> Result<(), DotnetError> {
        let parent = self.dir.parent().unwrap_or(&self.dir);
        std::fs::create_dir_all(parent)?;
        let arguments = ["tool", "install", PACKAGE, "--version", VERSION, "--tool-path"];
        let mut arguments: Vec<_> = arguments.iter().map(std::ffi::OsString::from).collect();
        arguments.push(self.dir.clone().into());
        dotnet.run(&arguments, parent, on_line)
    }

    pub fn command(&self, dotnet: &Dotnet, log_dir: &Path) -> Command {
        let mut command = Command::new(self.program());
        command.args(["--stdio", "--logLevel", "Warning", "--extensionLogDirectory"]).arg(log_dir);
        dotnet.add_to_environment(&mut command);
        command
    }
}

pub fn initialize_params(root: &Path) -> Value {
    let uri = path_to_uri(root);
    json!({
        "processId": std::process::id(),
        "rootUri": uri,
        "workspaceFolders": [{"uri": uri, "name": "olaria"}],
        "capabilities": {
            "workspace": {
                "configuration": true,
                "didChangeConfiguration": {"dynamicRegistration": true},
                "codeLens": {"refreshSupport": true},
                "inlayHint": {"refreshSupport": true},
                "semanticTokens": {"refreshSupport": true},
                "diagnostics": {"refreshSupport": true},
                "workspaceEdit": {"documentChanges": true, "resourceOperations": ["create", "rename"]},
                // Without dynamic registration, the server itself watches the project files.
                "didChangeWatchedFiles": {"dynamicRegistration": false},
                "symbol": {"dynamicRegistration": false},
                // The "Soluções" tree tells the server what it creates, renames and deletes.
                "fileOperations": {
                    "didCreate": true,
                    "didRename": true,
                    "didDelete": true,
                    "willRename": true,
                },
            },
            "textDocument": {
                "synchronization": {"didSave": true},
                "diagnostic": {"dynamicRegistration": true},
                "completion": {"completionItem": {
                    "documentationFormat": ["markdown", "plaintext"],
                    "resolveSupport": {"properties": ["documentation", "detail", "textEdit"]},
                }},
                "hover": {"contentFormat": ["markdown", "plaintext"]},
                "signatureHelp": {
                    "contextSupport": true,
                    "signatureInformation": {
                        "documentationFormat": ["markdown", "plaintext"],
                        "parameterInformation": {"labelOffsetSupport": true},
                        "activeParameterSupport": true,
                    },
                },
                "inlayHint": {"dynamicRegistration": false},
                "semanticTokens": {
                    // The names of the Razor colors come in the registration.
                    "dynamicRegistration": true,
                    "requests": {"range": true, "full": false},
                    "tokenTypes": [],
                    "tokenModifiers": ["static", "deprecated", "ReassignedVariable"],
                    "formats": ["relative"],
                    "augmentsSyntaxTokens": true,
                },
                "definition": {"linkSupport": false},
                "implementation": {"linkSupport": false},
                "typeDefinition": {"linkSupport": false},
                "callHierarchy": {"dynamicRegistration": false},
                "typeHierarchy": {"dynamicRegistration": false},
                "rename": {"prepareSupport": false},
                "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
                "codeAction": {
                    "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix", "refactor"]}},
                    "resolveSupport": {"properties": ["edit"]},
                },
            },
        },
    })
}

/// Parameters of `workspace/didCreateFiles` and `workspace/didDeleteFiles`.
pub fn files_params(paths: &[PathBuf]) -> Value {
    let files: Vec<Value> = paths.iter().map(|path| json!({"uri": path_to_uri(path)})).collect();
    json!({"files": files})
}

/// Parameters of `workspace/didChangeWatchedFiles` for files changed on disk (type 2).
pub fn changed_files_params(paths: &[PathBuf]) -> Value {
    let changes: Vec<Value> =
        paths.iter().map(|path| json!({"uri": path_to_uri(path), "type": 2})).collect();
    json!({"changes": changes})
}

/// Parameters of `workspace/willRenameFiles` and `workspace/didRenameFiles`.
pub fn rename_files_params(renames: &[(PathBuf, PathBuf)]) -> Value {
    let files: Vec<Value> = renames
        .iter()
        .map(|(old, new)| json!({"oldUri": path_to_uri(old), "newUri": path_to_uri(new)}))
        .collect();
    json!({"files": files})
}

/// Notification that makes the server load the solution: method and parameters.
pub fn open_notification(solution: &Solution) -> Option<(&'static str, Value)> {
    match solution.kind {
        // With unloaded projects, the server gets only the loaded ones.
        SolutionKind::Solution if !solution.unloaded.is_empty() && solution.base.is_none() => {
            let projects: Vec<_> = solution
                .projects()
                .into_iter()
                .filter(|project| solution.is_loaded(&project.file))
                .map(|project| path_to_uri(&project.file))
                .collect();
            Some(("project/open", json!({"projects": projects})))
        }
        SolutionKind::Solution => {
            Some(("solution/open", json!({"solution": path_to_uri(&solution.path)})))
        }
        SolutionKind::Project => {
            Some(("project/open", json!({"projects": [path_to_uri(&solution.path)]})))
        }
        // The server only understands projects; those in a folder must be found first.
        SolutionKind::Folder => {
            let projects: Vec<_> =
                crate::editing::search::list_files(std::slice::from_ref(&solution.root))
                    .into_iter()
                    .filter(|path| path.extension().is_some_and(|extension| extension == "csproj"))
                    .map(|path| path_to_uri(&path))
                    .collect();
            (!projects.is_empty()).then(|| ("project/open", json!({"projects": projects})))
        }
    }
}

/// `/a b/ç.cs` becomes `file:///a%20b/%C3%A7.cs`.
pub fn path_to_uri(path: &Path) -> String {
    use std::{fmt::Write as _, os::unix::ffi::OsStrExt as _};
    let mut uri = String::from("file://");
    for byte in path.as_os_str().as_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => {
                uri.push(char::from(*byte));
            }
            // Writing to a String does not fail.
            _ => write!(uri, "%{byte:02X}").unwrap_or_default(),
        }
    }
    uri
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt as _};
    let encoded = uri.strip_prefix("file://")?.as_bytes();
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut at = 0;
    while at < encoded.len() {
        let hex = (encoded[at] == b'%')
            .then(|| str::from_utf8(encoded.get(at + 1..at + 3)?).ok())
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        bytes.push(hex.unwrap_or(encoded[at]));
        at += if hex.is_some() { 3 } else { 1 };
    }
    Some(PathBuf::from(OsString::from_vec(bytes))).filter(|path| path.is_absolute())
}

/// Server log folder, recreated if needed.
pub fn log_dir(state: &Path) -> io::Result<PathBuf> {
    let dir = state.join("logs");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_operation_params_use_uris() {
        let created = files_params(&[PathBuf::from("/a b/Pedido.cs")]);
        assert_eq!(created, json!({"files": [{"uri": "file:///a%20b/Pedido.cs"}]}));
        let renamed = rename_files_params(&[(PathBuf::from("/a/A.cs"), PathBuf::from("/a/B.cs"))]);
        assert_eq!(
            renamed,
            json!({"files": [{"oldUri": "file:///a/A.cs", "newUri": "file:///a/B.cs"}]})
        );
        let capabilities = initialize_params(Path::new("/a"));
        assert_eq!(capabilities["capabilities"]["workspace"]["fileOperations"]["willRename"], true);
    }

    #[test]
    fn uris_round_trip() {
        for path in ["/a b/Café.Cli/50%.cs", "/x/#1?.cs", "/simples.cs"] {
            let uri = path_to_uri(Path::new(path));
            assert!(!uri.contains([' ', '#', '?', 'é']), "{uri}");
            assert_eq!(uri_to_path(&uri).as_deref(), Some(Path::new(path)));
        }
        assert_eq!(path_to_uri(Path::new("/a b")), "file:///a%20b");
        assert_eq!(uri_to_path("https://x"), None);
        assert_eq!(uri_to_path("file:///a%2").as_deref(), Some(Path::new("/a%2")));
    }
}
