//! Editor providers: completion, hover, definition and code actions.

use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::Result;
use gpui_kit::{
    App, Entity, SharedString, Task, WeakEntity, Window,
    component::input::{
        CodeActionProvider, CompletionProvider, DefinitionProvider, EditorState, HoverProvider,
        Rope, RopeExt as _,
    },
    component::{WindowExt as _, notification::Notification},
};
use lsp_types::{
    CodeAction, CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse,
    Documentation, Hover, Location, LocationLink,
};
use olaria_core::{
    language::{
        edit_plan::{Operation, operations},
        razor::{is_razor, name_start},
        refactoring::Refactoring,
    },
    protocol::rpc::{LspClient, RpcError},
};
use serde_json::Value;

use super::convert::{position_params, prepare_completions, request, utf16_offset, word_start};
use super::{
    CSharp, cancellable,
    razor::{self, Holes},
    refactor::code_action_params,
};
use crate::integrations::snippets::Snippets;
use crate::views::editor::{
    DocumentEvent, RefactorRequest,
    visuals::{Reference, ReferenceSource},
};

pub(super) struct Provider {
    pub(super) service: WeakEntity<CSharp>,
    pub(super) path: PathBuf,
    /// Only used in Razor.
    pub(super) holes: Holes,
}

impl Provider {
    /// The server, already holding the file's current text. The editor makes requests before announcing
    /// that the text changed, and the response would be about the previous text.
    pub(super) fn client(&self, text: &Rope, cx: &mut App) -> Option<Arc<LspClient>> {
        let text = text.to_string();
        self.service
            .update(cx, |service, _| {
                service.sync(&self.path, &text);
                service.client.clone()
            })
            .ok()?
    }

    /// The editor of the tab of this file.
    fn editor(&self, cx: &App) -> Option<Entity<EditorState>> {
        let service = self.service.upgrade()?;
        let panel = service.read(cx).documents.get(&self.path)?.panel.upgrade()?;
        Some(panel.read(cx).editor().clone())
    }

    /// Dropping the future before the answer cancels the request.
    pub(super) fn ask(
        &self,
        method: &str,
        text: &Rope,
        offset: usize,
        cx: &mut App,
    ) -> Option<impl Future<Output = Result<Value, RpcError>> + use<>> {
        let params = position_params(&self.path, text, offset);
        Some(cancellable(self.client(text, cx)?, method, params))
    }
}

/// The C# snippets, as completion items that type the shortcut: `Tab` then expands it, as in
/// Visual Studio.
fn snippet_completions(cx: &App) -> Vec<CompletionItem> {
    let Some(store) = Snippets::get(cx) else { return Vec::new() };
    store
        .catalog()
        .for_language("csharp")
        .into_iter()
        .filter(|snippet| snippet.kinds.expansion)
        .filter_map(|snippet| {
            let shortcut = snippet.shortcut.clone()?;
            Some(CompletionItem {
                label: shortcut,
                kind: Some(CompletionItemKind::SNIPPET),
                detail: Some(format!("Trecho de código: {}", snippet.title)),
                documentation: Some(Documentation::String(format!(
                    "{}\nPressione Tab para inserir.",
                    snippet.description
                ))),
                ..CompletionItem::default()
            })
        })
        .collect()
}

impl CompletionProvider for Provider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let (source, end) = (text.to_string(), offset);
        let is_page = is_razor(&self.path);
        if is_page && !razor::wants_completion(&source, end) {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }
        let name = is_page.then(|| name_start(&source, end)).flatten();
        let start = name.unwrap_or_else(|| word_start(&source, end));
        let typed = source[start..end].to_owned();
        let range =
            lsp_types::Range::new(text.offset_to_position(start), text.offset_to_position(end));
        // After a dot come members, not statements. Pages do not expand snippets.
        let snippets = match is_page || typed.is_empty() || source[..start].ends_with('.') {
            true => Vec::new(),
            false => snippet_completions(cx),
        };
        let Some(client) = self.client(text, cx) else {
            let items = prepare_completions(snippets, &typed, range);
            return Task::ready(Ok(CompletionResponse::Array(items)));
        };
        let empty = || Ok(CompletionResponse::Array(Vec::new()));
        let mut params = position_params(&self.path, text, end);
        if is_page {
            // Razor answers nothing without it. 1 is "invoked".
            params["context"] = serde_json::json!({"triggerKind": 1});
        }
        let holes = self.holes.clone();
        cx.spawn(async move |cx| {
            // Right after loading, the server responds empty until it finishes the first analysis.
            // Typing another letter discards this task, so retrying does not pile up requests.
            let mut response = None;
            for _ in 0..12 {
                let pending = request(&client, "textDocument/completion", params.clone());
                response = serde_json::from_value::<Option<CompletionResponse>>(pending.await?)?;
                if response.is_some() {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(250)).await;
            }
            let mut items = match response {
                Some(CompletionResponse::Array(items)) => items,
                Some(CompletionResponse::List(list)) => list.items,
                None => return empty(),
            };
            // Olaria's snippets take the place of the server's, which Tab would not expand.
            items.retain(|item| item.kind != Some(CompletionItemKind::SNIPPET));
            items.extend(snippets);
            let mut items = prepare_completions(items, &typed, range);
            holes.take_from(&mut items);
            // Documentation comes only on demand; the first item's is the one shown on opening.
            if let Some(first) = items.first_mut()
                && first.data.is_some()
                && let Ok(params) = serde_json::to_value(&*first)
                && let Ok(resolved) = request(&client, "completionItem/resolve", params).await
                && let Ok(resolved) = serde_json::from_value::<CompletionItem>(resolved)
            {
                first.detail = resolved.detail;
                first.documentation = resolved.documentation.filter(|documentation| {
                    !matches!(documentation, Documentation::String(text) if text.is_empty())
                });
            }
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, cx: &mut App) -> bool {
        // Pasting a snippet does not open completions; typing does.
        let mut chars = new_text.chars();
        if is_razor(&self.path) {
            let (Some(c), None) = (chars.next(), chars.next()) else { return false };
            if matches!(c, '>' | '/')
                && let Some(editor) = self.editor(cx)
            {
                razor::close_tag(editor, cx);
            }
            return razor::is_trigger(c);
        }
        matches!((chars.next(), chars.next()), (Some(c), None) if c.is_alphabetic() || c == '_' || c == '.')
    }
}

impl HoverProvider for Provider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        let Some(request) = self.ask("textDocument/hover", text, offset, cx) else {
            return Task::ready(Ok(None));
        };
        cx.spawn(async move |_| Ok(serde_json::from_value(request.await?)?))
    }
}

impl DefinitionProvider for Provider {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<LocationLink>>> {
        let Some(request) = self.ask("textDocument/definition", text, offset, cx) else {
            return Task::ready(Ok(Vec::new()));
        };
        cx.spawn(async move |_| {
            let locations: Option<Vec<Location>> = serde_json::from_value(request.await?)?;
            let link = |location: Location| LocationLink {
                origin_selection_range: None,
                target_uri: location.uri,
                target_range: location.range,
                target_selection_range: location.range,
            };
            Ok(locations.unwrap_or_default().into_iter().map(link).collect())
        })
    }
}

impl ReferenceSource for Provider {
    /// Roslyn tells reads from writes, which Visual Studio shows in a stronger shade.
    fn references(
        &self,
        text: &Rope,
        offset: usize,
        cx: &mut App,
    ) -> Option<Task<Result<Vec<Reference>>>> {
        let request = self.ask("textDocument/documentHighlight", text, offset, cx)?;
        let text = text.clone();
        Some(cx.spawn(async move |_| {
            let found: Option<Vec<lsp_types::DocumentHighlight>> =
                serde_json::from_value(request.await?)?;
            let reference = |highlight: lsp_types::DocumentHighlight| Reference {
                range: utf16_offset(&text, highlight.range.start)
                    ..utf16_offset(&text, highlight.range.end),
                write: highlight.kind == Some(lsp_types::DocumentHighlightKind::WRITE),
            };
            Ok(found.unwrap_or_default().into_iter().map(reference).collect())
        }))
    }
}

impl CodeActionProvider for Provider {
    fn id(&self) -> SharedString {
        "csharp".into()
    }

    fn code_actions(
        &self,
        state: Entity<EditorState>,
        range: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<CodeAction>>> {
        let text = &state.read(cx).text().clone();
        let Some(client) = self.client(text, cx) else { return Task::ready(Ok(Vec::new())) };
        let params = code_action_params(&self.path, text, range);
        cx.spawn(async move |_| {
            let actions = request(&client, "textDocument/codeAction", params).await?;
            let mut actions: Vec<CodeAction> =
                serde_json::from_value::<Option<_>>(actions)?.unwrap_or_default();
            // Actions with a submenu only work by choosing one of the inner items.
            actions.retain(|action| !has_nested(action));
            Ok(actions)
        })
    }

    fn perform_code_action(
        &self,
        state: Entity<EditorState>,
        action: CodeAction,
        _: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<()>> {
        // These do more than the server's edits: a new name to choose, a file for the interface.
        let known = serde_json::to_value(&action)
            .ok()
            .and_then(|action| Refactoring::ALL.into_iter().find(|it| it.matches(&action)));
        if let Some(refactoring) = known {
            let open = self.service.read_with(cx, |service, _| {
                service.documents.get(&self.path).map(|open| open.panel.clone())
            });
            let Some(panel) = open.ok().flatten() else { return Task::ready(Ok(())) };
            return cx.spawn(async move |cx| {
                panel.update(cx, |_, cx| {
                    cx.emit(DocumentEvent::Refactor(RefactorRequest::Run(refactoring)));
                })
            });
        }
        let window = window.window_handle();
        let provider = Self {
            service: self.service.clone(),
            path: self.path.clone(),
            holes: self.holes.clone(),
        };
        // The kit calls this from inside an editor update, and reading it here would crash the
        // app. Inside the task, the update has already finished.
        cx.spawn(async move |cx| {
            let Self { service, path, .. } = &provider;
            let (client, before) = cx.update(|cx| {
                let text = state.read(cx).text().clone();
                let before = service.read_with(cx, |service, cx| service.open_texts(cx));
                (provider.client(&text, cx), before.unwrap_or_default())
            });
            let Some(client) = client else { return Ok(()) };
            let title = SharedString::from(action.title.clone());
            let result = resolve(&client, action).await;
            let problem = match result {
                Ok(operations) if operations.is_empty() => {
                    "Esta ação não tem o que mudar aqui.".to_owned()
                }
                Ok(operations) => {
                    service.update(cx, |service, cx| {
                        let open = service.documents.get(path);
                        if let Some(panel) = open.and_then(|open| open.panel.upgrade()) {
                            let event = RefactorRequest::Apply(title, operations, before);
                            let event = DocumentEvent::Refactor(event);
                            panel.update(cx, |_, cx| cx.emit(event));
                        }
                    })?;
                    return Ok(());
                }
                Err(error) => format!("Não foi possível aplicar a ação: {error}"),
            };
            window
                .update(cx, |_, window, cx| {
                    window.push_notification(Notification::warning(problem), cx);
                })
                .ok();
            Ok(())
        })
    }
}

/// Asks the server for what a chosen action changes.
pub(super) async fn resolve(client: &LspClient, action: CodeAction) -> Result<Vec<Operation>> {
    let edit = match action.edit {
        Some(edit) => Some(edit),
        None => {
            let flavors = action.data.as_ref().and_then(|data| data.get("FixAllFlavors"));
            let is_fix_all = flavors.is_some_and(Value::is_array);
            let mut params = serde_json::to_value(&action)?;
            let method = match is_fix_all {
                true => {
                    // shortcut: "Fix All" applies to the file; project and solution scopes would need
                    // a screen to choose from.
                    params["scope"] = "Document".into();
                    "codeAction/resolveFixAll"
                }
                false => "codeAction/resolve",
            };
            let resolved = request(client, method, params).await?;
            serde_json::from_value::<CodeAction>(resolved)?.edit
        }
    };
    let Some(edit) = edit else { return Ok(Vec::new()) };
    Ok(operations(&serde_json::to_value(edit)?)?)
}

pub(super) fn has_nested(action: &CodeAction) -> bool {
    let nested = action.data.as_ref().and_then(|data| data.get("NestedCodeActions"));
    nested.and_then(Value::as_array).is_some_and(|nested| !nested.is_empty())
}
