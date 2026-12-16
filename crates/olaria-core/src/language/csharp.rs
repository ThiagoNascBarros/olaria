//! Servidor de linguagem do C#: instalação, início e parâmetros.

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

/// Versão testada com a Olaria. O pacote só publica versões de prévia.
const VERSION: &str = "5.13.0-1.26514.10";
const PACKAGE: &str = "roslyn-language-server";

/// Onde o servidor fica instalado, para cada versão.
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

    /// Baixa o servidor do NuGet.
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
                "diagnostics": {"refreshSupport": true},
                "workspaceEdit": {"documentChanges": true, "resourceOperations": ["create"]},
                // Sem registro dinâmico, o próprio servidor vigia os arquivos do projeto.
                "didChangeWatchedFiles": {"dynamicRegistration": false},
            },
            "textDocument": {
                "synchronization": {"didSave": true},
                "diagnostic": {"dynamicRegistration": true},
                "completion": {"completionItem": {
                    "documentationFormat": ["markdown", "plaintext"],
                    "resolveSupport": {"properties": ["documentation", "detail", "textEdit"]},
                }},
                "hover": {"contentFormat": ["markdown", "plaintext"]},
                "definition": {"linkSupport": false},
                "rename": {"prepareSupport": false},
                "codeAction": {
                    "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix", "refactor"]}},
                    "resolveSupport": {"properties": ["edit"]},
                },
            },
        },
    })
}

/// Notificação que faz o servidor carregar a solução: método e parâmetros.
pub fn open_notification(solution: &Solution) -> Option<(&'static str, Value)> {
    match solution.kind {
        SolutionKind::Solution => {
            Some(("solution/open", json!({"solution": path_to_uri(&solution.path)})))
        }
        SolutionKind::Project => {
            Some(("project/open", json!({"projects": [path_to_uri(&solution.path)]})))
        }
        // O servidor só entende projetos; os de uma pasta precisam ser procurados antes.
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

/// `/a b/ç.cs` vira `file:///a%20b/%C3%A7.cs`.
pub fn path_to_uri(path: &Path) -> String {
    use std::{fmt::Write as _, os::unix::ffi::OsStrExt as _};
    let mut uri = String::from("file://");
    for byte in path.as_os_str().as_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => {
                uri.push(char::from(*byte));
            }
            // Escrever em uma String não falha.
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

/// Pasta de registros do servidor, recriada se preciso.
pub fn log_dir(state: &Path) -> io::Result<PathBuf> {
    let dir = state.join("logs");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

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
