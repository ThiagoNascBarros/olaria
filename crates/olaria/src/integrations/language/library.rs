//! Finds a type of a library, which no file of the solution mentions (OLARIA-048). The server only
//! answers about places in files, so a closed file of the project is shown to it with one more
//! line, that names the type. Nothing changes on disk.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use anyhow::Result;
use olaria_core::language::{
    csharp::path_to_uri,
    library_type::{closed_file, mention},
    navigation::{Target, targets},
};
use serde_json::json;

use super::{CSharp, convert::request};

impl CSharp {
    /// Where the server wrote the code of `type_name`, a type of a library that `project` uses.
    /// `None` until the server is ready.
    pub fn library_type(
        &self,
        project: &Path,
        type_name: &str,
    ) -> Option<impl Future<Output = Result<Option<Target>>> + use<>> {
        let client = self.ready_client()?;
        let folder = project.parent()?.to_path_buf();
        let open: HashSet<PathBuf> = self.documents.keys().cloned().collect();
        let (line, column) = mention(type_name);
        Some(async move {
            let Some(path) = closed_file(&folder, &open) else { return Ok(None) };
            let mut text = fs::read_to_string(&path)?;
            text.push('\n');
            let row = text.matches('\n').count();
            text.push_str(&line);
            let uri = path_to_uri(&path);
            client.notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uri, "languageId": "csharp", "version": 1, "text": text,
                }}),
            );
            let params = json!({
                "textDocument": {"uri": uri},
                "position": {"line": row, "character": column},
            });
            let answer = request(&client, "textDocument/definition", params).await;
            client.notify("textDocument/didClose", json!({"textDocument": {"uri": uri}}));
            Ok(targets(&answer?).into_iter().next())
        })
    }
}
