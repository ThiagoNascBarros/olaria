//! Runs a cleanup profile over a file (OLARIA-044). Each fix changes the text the next one is asked
//! about, so the server is shown the text of every step, but the tab and the disk only the last.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Result, anyhow};
use gpui_kit::{AppContext as _, AsyncApp, Context, WeakEntity};
use olaria_core::{
    editing::edits,
    language::{
        cleanup::{Cleanup, Fix, Fixer, MOST_STEPS},
        csharp::path_to_uri,
        edit_plan::{Operation, operations},
    },
    protocol::rpc::LspClient,
    support::process::Cancel,
};
use serde_json::{Value, json};

use super::{CSharp, convert::request};

/// A file to clean, with lines ending in `\n`.
pub struct Source {
    pub path: PathBuf,
    pub text: String,
    /// The size of the indent and whether it uses tabs.
    pub indent: (usize, bool),
}

impl CSharp {
    /// The text of the file after the profile. `None` until the server is ready. Cancelled, it
    /// ends with an error after the step it is in; past `limit`, right away.
    pub fn clean(
        &mut self,
        source: Source,
        fixers: &[Fixer],
        cancel: Cancel,
        limit: Option<Duration>,
        cx: &mut Context<Self>,
    ) -> Option<impl Future<Output = Result<String>> + use<>> {
        let client = self.ready_client()?;
        let cleanup = Cleanup::new(fixers);
        let mut shown = Shown { client, version: 1, path: source.path.clone(), open: false };
        shown.open = self.documents.contains_key(&source.path);
        if shown.open {
            self.send(&source.path, &source.text);
            self.drafting = Some(source.path.clone());
        } else {
            shown.client.notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": path_to_uri(&source.path),
                    "languageId": "csharp",
                    "version": 1,
                    "text": source.text,
                }}),
            );
        }
        let (sender, receiver) = async_channel::bounded(1);
        if let Some(limit) = limit {
            let timer = cx.background_executor().timer(limit);
            let (sender, cancel) = (sender.clone(), cancel.clone());
            cx.background_spawn(async move {
                timer.await;
                cancel.cancel();
                sender.try_send(Err(anyhow!("o C# não respondeu a tempo."))).ok();
            })
            .detach();
        }
        // On its own, as the server must go back to the text of the tab whatever happens.
        cx.spawn(async move |this, cx| {
            let cleaned = run(&this, &mut shown, source, cleanup, &cancel, cx).await;
            shown.end(&this, cx);
            sender.try_send(cleaned).ok();
        })
        .detach();
        Some(async move { receiver.recv().await? })
    }
}

/// The file as the server sees it while it is cleaned.
struct Shown {
    client: Arc<LspClient>,
    path: PathBuf,
    version: i32,
    /// Whether it has a tab, whose text the server goes back to in the end.
    open: bool,
}

impl Shown {
    fn show(&mut self, this: &WeakEntity<CSharp>, text: &str, cx: &mut AsyncApp) {
        if self.open {
            this.update(cx, |this, _| this.send(&self.path, text)).ok();
            return;
        }
        self.version += 1;
        self.client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": path_to_uri(&self.path), "version": self.version},
                "contentChanges": [{"text": text}],
            }),
        );
    }

    fn end(&self, this: &WeakEntity<CSharp>, cx: &mut AsyncApp) {
        if !self.open {
            let uri = path_to_uri(&self.path);
            return self
                .client
                .notify("textDocument/didClose", json!({"textDocument": {"uri": uri}}));
        }
        this.update(cx, |this, cx| {
            this.drafting = None;
            let panel = this.documents.get(&self.path).and_then(|open| open.panel.upgrade());
            if let Some(panel) = panel {
                let now = panel.read(cx).text(cx);
                this.sync(&self.path, &now);
            }
        })
        .ok();
    }
}

async fn run(
    this: &WeakEntity<CSharp>,
    shown: &mut Shown,
    source: Source,
    mut cleanup: Cleanup,
    cancel: &Cancel,
    cx: &mut AsyncApp,
) -> Result<String> {
    let mut text = source.text;
    let uri = path_to_uri(&source.path);
    let check = || match cancel.is_cancelled() {
        true => Err(anyhow!("A limpeza foi cancelada.")),
        false => Ok(()),
    };
    if cleanup.fixes() {
        for _ in 0..MOST_STEPS {
            check()?;
            let end = json!({"line": text.matches('\n').count() + 1, "character": 0});
            let params = json!({
                "textDocument": {"uri": uri},
                "range": {"start": {"line": 0, "character": 0}, "end": end},
                "context": {"diagnostics": []},
            });
            let actions = request(&shown.client, "textDocument/codeAction", params).await?;
            let Some(fix) = cleanup.next(&actions) else { break };
            let fixed = apply(&text, &resolve(&shown.client, fix).await?, &source.path)?;
            if fixed != text {
                text = fixed;
                shown.show(this, &text, cx);
            }
        }
    }
    check()?;
    if cleanup.formats() {
        let (size, tabs) = source.indent;
        let params = json!({
            "textDocument": {"uri": uri},
            "options": {"tabSize": size, "insertSpaces": !tabs},
        });
        let edits = request(&shown.client, "textDocument/formatting", params).await?;
        let edit = json!({"documentChanges": [{"textDocument": {"uri": uri}, "edits": edits}]});
        text = apply(&text, &edit, &source.path)?;
    }
    Ok(text)
}

/// The change of the fix, in the whole file if it can.
async fn resolve(client: &Arc<LspClient>, fix: Fix) -> Result<Value> {
    let single = request(client, "codeAction/resolve", fix.action.clone()).await?;
    if let Some(everywhere) = fix.everywhere(&single["edit"]) {
        // Some fixes say they have it and then fail; the one alone still helps.
        let all = request(client, "codeAction/resolveFixAll", everywhere).await;
        if let Ok(all) = all
            && !all["edit"].is_null()
        {
            return Ok(all["edit"].clone());
        }
    }
    Ok(single["edit"].clone())
}

/// Only what the edit changes in this file: a cleanup never creates or moves others.
fn apply(text: &str, edit: &Value, path: &Path) -> Result<String> {
    let mut text = text.to_owned();
    for operation in operations(edit)? {
        if let Operation::Edit(file, changes) = operation
            && file == path
        {
            text = edits::apply(&text, &changes);
        }
    }
    Ok(text)
}
