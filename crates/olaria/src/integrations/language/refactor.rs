//! Editar › Refatorar (OLARIA-043): asks the server for a refactoring of the selection and turns
//! the answer into a plan, without changing anything.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::Result;
use gpui_kit::{
    App, AppContext as _, AsyncApp, Context, Entity, Task, WeakEntity, component::input::Rope,
};
use olaria_core::{
    editing::document::Document,
    language::{
        csharp::path_to_uri,
        edit_plan::{Draft, EditPlan, Operation},
        refactoring::Refactoring,
    },
    protocol::rpc::LspClient,
};
use serde_json::{Value, json};

use super::{
    CSharp, OpenTexts, cancellable,
    convert::{request, utf16_position},
    provider::{Provider, resolve},
};
use crate::views::editor::{DocumentPanel, refactoring::RefactoringSource};

pub(super) fn code_action_params(path: &Path, text: &Rope, range: Range<usize>) -> Value {
    json!({
        "textDocument": {"uri": path_to_uri(path)},
        "range": {
            "start": utf16_position(text, range.start),
            "end": utf16_position(text, range.end),
        },
        "context": {"diagnostics": []},
    })
}

impl RefactoringSource for Provider {
    fn refactorings(
        &self,
        text: &Rope,
        selection: Range<usize>,
        cx: &mut App,
    ) -> Option<Task<Result<Vec<Refactoring>>>> {
        if !self.service.read_with(cx, |service, _| service.is_ready()).unwrap_or_default() {
            return None;
        }
        let client = self.client(text, cx)?;
        let params = code_action_params(&self.path, text, selection);
        let request = cancellable(client, "textDocument/codeAction", params);
        Some(cx.spawn(async move |_| Ok(Refactoring::offered(&request.await?))))
    }
}

/// What the operations change. `open` has the texts of the open files; the rest come from disk.
pub fn plan(operations: Vec<Operation>, open: OpenTexts, cx: &App) -> Task<Result<EditPlan>> {
    cx.background_spawn(async move {
        let mut draft = Draft::default();
        draft.run(operations, reader(&open))?;
        Ok(draft.plan())
    })
}

fn reader(open: &OpenTexts) -> impl Fn(&Path) -> Option<String> {
    |path| match open.get(path) {
        Some(text) => Some(text.to_string()),
        None => Document::open(path).ok().map(|(_, text)| text),
    }
}

impl CSharp {
    /// Runs a refactoring on the selection, as a plan. `None` inside when the server does not
    /// offer it there; `None` outside until the server is ready.
    pub fn refactor(
        &mut self,
        refactoring: Refactoring,
        panel: &Entity<DocumentPanel>,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<Option<EditPlan>>>> {
        let client = self.ready_client()?;
        let (path, text, selection) = {
            let panel = panel.read(cx);
            let editor = panel.editor().read(cx);
            let path = panel.document().path().to_path_buf();
            (path, editor.text().clone(), editor.selected_range())
        };
        self.sync(&path, &text.to_string());
        let mut open = self.open_texts(cx);
        // Of a peek, whose file may have no tab.
        open.entry(path.clone()).or_insert_with(|| text.to_string().into());
        let params = code_action_params(&path, &text, selection);
        Some(cx.spawn(async move |this, cx| {
            let Some(operations) = ask(&client, refactoring, params).await? else {
                return Ok(None);
            };
            let drafting = cx.background_spawn({
                let open = open.clone();
                async move {
                    let mut draft = Draft::default();
                    draft.run(operations, reader(&open)).map(|()| draft)
                }
            });
            let mut draft = drafting.await?;
            if refactoring == Refactoring::ExtractInterface
                && let Some(apart) = in_own_file(&this, &client, &path, &draft, cx).await
            {
                draft = apart;
            }
            Ok(Some(draft.plan()))
        }))
    }
}

async fn ask(
    client: &Arc<LspClient>,
    refactoring: Refactoring,
    params: Value,
) -> Result<Option<Vec<Operation>>> {
    let actions = request(client, "textDocument/codeAction", params).await?;
    let Some(action) = refactoring.find(&actions) else { return Ok(None) };
    Ok(Some(resolve(client, serde_json::from_value(action.clone())?).await?))
}

/// Without Visual Studio's dialog, the server leaves the new interface above the class. Shows it
/// that text for a moment, to have it move the interface to a file of its own, as the dialog
/// does by default. `None` leaves the interface where it is.
async fn in_own_file(
    this: &WeakEntity<CSharp>,
    client: &Arc<LspClient>,
    path: &PathBuf,
    draft: &Draft,
    cx: &mut AsyncApp,
) -> Option<Draft> {
    let text = draft.text(path)?.to_owned();
    let name = interface_name(draft, path)?;
    let params = code_action_params(path, &Rope::from(text.as_str()), name..name);
    let real = this
        .update(cx, |this, cx| {
            let panel = this.documents.get(path)?.panel.upgrade()?;
            this.send(path, &text);
            this.drafting = Some(path.clone());
            Some(panel.read(cx).text(cx))
        })
        .ok()
        .flatten()?;
    let moved = ask(client, Refactoring::MoveType, params).await;
    this.update(cx, |this, cx| {
        let open = this.documents.get(path).and_then(|open| open.panel.upgrade());
        let now = open.map_or(real, |panel| panel.read(cx).text(cx));
        this.drafting = None;
        this.sync(path, &now);
    })
    .ok();
    let mut apart = draft.clone();
    // The new file does not exist, and the class is already in the draft.
    apart.run(moved.ok()??, |_| None).ok()?;
    Some(apart)
}

/// Where the name of the interface that was just extracted is.
fn interface_name(draft: &Draft, path: &Path) -> Option<usize> {
    const KEYWORD: &str = "interface ";
    let plan = draft.clone().plan();
    let file = plan.files.iter().find(|file| file.path == path)?;
    let added = file.changes.iter().find(|change| change.added.contains(KEYWORD))?;
    // Lines do not repeat before the first change, and the interface comes before the class.
    let from = added.range.start;
    let at = draft.text(path)?.get(from..)?.find(KEYWORD)?;
    Some(from + at + KEYWORD.len())
}
