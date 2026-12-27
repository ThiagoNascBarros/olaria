//! The language servers of the web files (OLARIA-069): CSS, HTML, JavaScript and TypeScript, as
//! Visual Studio offers them. They are the servers of VS Code, installed with `npm` in the tools
//! folder the first time a file of theirs opens. Without Node.js, the files open as text.

use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde_json::{Value, json};

/// The packages, pinned so every machine gets the same servers.
pub const PACKAGES: [&str; 3] =
    ["vscode-langservers-extracted@4.10.0", "typescript@5.9.3", "typescript-language-server@4.4.1"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebServer {
    Css,
    Html,
    Script,
}

impl WebServer {
    pub const ALL: [Self; 3] = [Self::Css, Self::Html, Self::Script];

    /// The server of a file, by its extension.
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "css" | "scss" | "less" => Some(Self::Css),
            "html" | "htm" => Some(Self::Html),
            "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" => Some(Self::Script),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Css => "CSS",
            Self::Html => "HTML",
            Self::Script => "JavaScript/TypeScript",
        }
    }

    fn program(self) -> &'static str {
        match self {
            Self::Css => "vscode-css-language-server",
            Self::Html => "vscode-html-language-server",
            Self::Script => "typescript-language-server",
        }
    }

    /// The `languageId` of a file for the server.
    pub fn language_id(path: &Path) -> &'static str {
        let extension = path.extension().and_then(|it| it.to_str()).unwrap_or_default();
        match extension.to_ascii_lowercase().as_str() {
            "scss" => "scss",
            "less" => "less",
            "css" => "css",
            "html" | "htm" => "html",
            "ts" | "mts" | "cts" => "typescript",
            "tsx" => "typescriptreact",
            "jsx" => "javascriptreact",
            _ => "javascript",
        }
    }

    /// What the server needs to answer formatting: the CSS and HTML servers only format when
    /// asked to at the start.
    pub fn initialization_options(self) -> Value {
        match self {
            Self::Css | Self::Html => json!({"provideFormatter": true}),
            Self::Script => json!({"preferences": {"includeCompletionsForModuleExports": true}}),
        }
    }
}

/// Where the servers are installed: one `npm` folder for all of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebServers {
    folder: PathBuf,
}

impl WebServers {
    pub fn new(tools_dir: &Path) -> Self {
        Self { folder: tools_dir.join("web-languages") }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn program(&self, server: WebServer) -> PathBuf {
        self.folder.join("node_modules/.bin").join(server.program())
    }

    pub fn is_installed(&self) -> bool {
        WebServer::ALL.iter().all(|server| self.program(*server).exists())
    }

    /// Installs the packages with `npm`. The error says when Node.js is missing.
    pub fn install(&self, npm: &Path) -> io::Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        let output = Command::new(npm)
            .arg("install")
            .arg("--prefix")
            .arg(&self.folder)
            .args(["--no-audit", "--no-fund", "--loglevel=error"])
            .args(PACKAGES)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => io::Error::new(
                    io::ErrorKind::NotFound,
                    "o npm não foi encontrado: instale o Node.js para ter CSS, HTML, JavaScript e TypeScript",
                ),
                _ => error,
            })?;
        if !output.status.success() {
            let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(io::Error::other(format!("npm install falhou: {message}")));
        }
        Ok(())
    }

    pub fn command(&self, server: WebServer) -> Command {
        let mut command = Command::new(self.program(server));
        command.arg("--stdio");
        command
    }
}

/// `npm` on the `PATH`, or `None` without Node.js.
pub fn find_npm(path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?).map(|dir| dir.join("npm")).find(|npm| npm.is_file())
}

/// The `initialize` of a web server, at the solution folder.
pub fn initialize_params(server: WebServer, root: &Path) -> Value {
    let uri = crate::language::csharp::path_to_uri(root);
    json!({
        "processId": std::process::id(),
        "rootUri": uri,
        "workspaceFolders": [{"uri": uri, "name": root.file_name().and_then(|it| it.to_str()).unwrap_or("raiz")}],
        "initializationOptions": server.initialization_options(),
        "capabilities": {
            "textDocument": {
                "synchronization": {"didSave": true},
                "completion": {"completionItem": {"snippetSupport": true, "documentationFormat": ["markdown", "plaintext"]}},
                "hover": {"contentFormat": ["markdown", "plaintext"]},
                "publishDiagnostics": {"relatedInformation": false},
                "formatting": {},
            },
            "workspace": {"configuration": true, "workspaceFolders": true},
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_extension_has_its_server_and_language() {
        assert_eq!(WebServer::of(Path::new("a/site.CSS")), Some(WebServer::Css));
        assert_eq!(WebServer::of(Path::new("index.html")), Some(WebServer::Html));
        assert_eq!(WebServer::of(Path::new("app.tsx")), Some(WebServer::Script));
        assert_eq!(WebServer::of(Path::new("Program.cs")), None);
        assert_eq!(WebServer::language_id(Path::new("app.tsx")), "typescriptreact");
        assert_eq!(WebServer::language_id(Path::new("site.scss")), "scss");
        assert_eq!(WebServer::language_id(Path::new("x.mjs")), "javascript");
    }

    #[test]
    fn servers_live_in_the_tools_folder() {
        let servers = WebServers::new(Path::new("/t"));
        assert_eq!(servers.folder(), Path::new("/t/web-languages"));
        assert!(!servers.is_installed());
        let command = servers.command(WebServer::Css);
        assert_eq!(
            command.get_program(),
            "/t/web-languages/node_modules/.bin/vscode-css-language-server"
        );
        let params = initialize_params(WebServer::Css, Path::new("/s/Loja"));
        assert_eq!(params["initializationOptions"]["provideFormatter"], true);
        assert_eq!(params["rootUri"], "file:///s/Loja");
    }

    #[test]
    fn npm_is_found_on_the_path() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(find_npm(Some(dir.path().as_os_str())), None);
        std::fs::write(dir.path().join("npm"), "").unwrap();
        assert_eq!(find_npm(Some(dir.path().as_os_str())), Some(dir.path().join("npm")));
        assert_eq!(find_npm(None), None);
    }
}
