//! Finds a type of a library, which no file of the solution mentions (OLARIA-048). The server only
//! answers about places in files, so a closed file of the project is shown to it with one more
//! line, that names the type. Nothing changes on disk.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::Result;
use gpui_kit::{App, AppContext as _};
use olaria_core::language::{
    csharp::path_to_uri,
    library_type::{closed_file, mention},
    navigation::{Target, targets},
};
use serde_json::json;

use super::{CSharp, convert::request};

/// A file of the project that is in no tab, and its text.
fn read_closed_file(
    folder: &Path,
    open: &HashSet<PathBuf>,
) -> io::Result<Option<(PathBuf, String)>> {
    let Some(path) = closed_file(folder, open) else { return Ok(None) };
    let text = fs::read_to_string(&path)?;
    Ok(Some((path, text)))
}

impl CSharp {
    /// Where the server wrote the code of `type_name`, a type of a library that `project` uses.
    /// `None` until the server is ready.
    pub fn library_type(
        &self,
        project: &Path,
        type_name: &str,
        cx: &App,
    ) -> Option<impl Future<Output = Result<Option<Target>>> + use<>> {
        let client = self.ready_client()?;
        let folder = project.parent()?.to_path_buf();
        let open: HashSet<PathBuf> = self.documents.keys().cloned().collect();
        let (line, column) = mention(type_name);
        let reading = cx.background_spawn(async move { read_closed_file(&folder, &open) });
        Some(async move {
            let Some((path, mut text)) = reading.await? else { return Ok(None) };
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
