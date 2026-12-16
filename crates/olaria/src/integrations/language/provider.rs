//! Provedores do editor: completar, hover, definição e ações de código.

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
    CodeAction, CompletionContext, CompletionItem, CompletionResponse, Documentation, Hover,
    Location, LocationLink,
};
use olaria_core::{
    language::csharp::path_to_uri,
    protocol::rpc::{LspClient, RpcError},
};
use serde_json::{Value, json};

use super::convert::{
    file_edits, position_params, prepare_completions, request, utf16_position, word_start,
};
use super::{CSharp, FileEdits};
use crate::views::editor::DocumentEvent;

pub(super) struct Provider {
    pub(super) service: WeakEntity<CSharp>,
    pub(super) path: PathBuf,
}

impl Provider {
    /// O servidor, já com o texto atual do arquivo. O editor faz pedidos antes de avisar que o
    /// texto mudou, e a resposta seria sobre o texto anterior.
    fn client(&self, text: &Rope, cx: &mut App) -> Option<Arc<LspClient>> {
        let text = text.to_string();
        self.service
            .update(cx, |service, _| {
                service.sync(&self.path, &text);
                service.client.clone()
            })
            .ok()?
    }

    fn ask(
        &self,
        method: &str,
        text: &Rope,
        offset: usize,
        cx: &mut App,
    ) -> Option<impl Future<Output = Result<Value, RpcError>> + use<>> {
        let params = position_params(&self.path, text, offset);
        Some(request(&*self.client(text, cx)?, method, params))
    }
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
        let start = word_start(&source, end);
        let typed = source[start..end].to_owned();
        let range =
            lsp_types::Range::new(text.offset_to_position(start), text.offset_to_position(end));
        let empty = || Ok(CompletionResponse::Array(Vec::new()));
        let Some(client) = self.client(text, cx) else { return Task::ready(empty()) };
        let params = position_params(&self.path, text, end);
        cx.spawn(async move |cx| {
            // Logo depois de carregar, o servidor responde vazio até terminar a primeira análise.
            // Digitar outra letra descarta esta tarefa, então insistir não acumula pedidos.
            let mut response = None;
            for _ in 0..12 {
                let pending = request(&client, "textDocument/completion", params.clone());
                response = serde_json::from_value::<Option<CompletionResponse>>(pending.await?)?;
                if response.is_some() {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(250)).await;
            }
            let items = match response {
                Some(CompletionResponse::Array(items)) => items,
                Some(CompletionResponse::List(list)) => list.items,
                None => return empty(),
            };
            let mut items = prepare_completions(items, &typed, range);
            // A documentação vem só sob demanda; a do primeiro item é a que aparece ao abrir.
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

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        // Colar um trecho não abre sugestões; digitar, sim.
        let mut chars = new_text.chars();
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
        let params = json!({
            "textDocument": {"uri": path_to_uri(&self.path)},
            "range": {
                "start": utf16_position(text, range.start),
                "end": utf16_position(text, range.end),
            },
            "context": {"diagnostics": []},
        });
        cx.spawn(async move |_| {
            let actions = request(&client, "textDocument/codeAction", params).await?;
            let mut actions: Vec<CodeAction> =
                serde_json::from_value::<Option<_>>(actions)?.unwrap_or_default();
            // Ações com submenu só funcionam escolhendo um dos itens internos.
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
        let window = window.window_handle();
        let provider = Self { service: self.service.clone(), path: self.path.clone() };
        // O kit chama isto de dentro de uma alteração do editor, e lê-lo aqui derrubaria o
        // aplicativo. Dentro da tarefa, a alteração já terminou.
        cx.spawn(async move |cx| {
            let Self { service, path } = &provider;
            let (client, before) = cx.update(|cx| {
                let text = state.read(cx).text().clone();
                let before = service.read_with(cx, |service, cx| service.open_texts(cx));
                (provider.client(&text, cx), before.unwrap_or_default())
            });
            let Some(client) = client else { return Ok(()) };
            let result = resolve(&client, action).await;
            let problem = match result {
                Ok(edits) if edits.is_empty() => "Esta ação não tem o que mudar aqui.".to_owned(),
                Ok(edits) => {
                    service.update(cx, |service, cx| {
                        let open = service.documents.get(path);
                        if let Some(panel) = open.and_then(|open| open.panel.upgrade()) {
                            let event = DocumentEvent::ApplyEdits(edits, before);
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

/// Pede ao servidor as trocas de uma ação escolhida.
pub(super) async fn resolve(client: &LspClient, action: CodeAction) -> Result<FileEdits> {
    let edit = match action.edit {
        Some(edit) => Some(edit),
        None => {
            let flavors = action.data.as_ref().and_then(|data| data.get("FixAllFlavors"));
            let is_fix_all = flavors.is_some_and(Value::is_array);
            let mut params = serde_json::to_value(&action)?;
            let method = match is_fix_all {
                true => {
                    // shortcut: "Corrigir Tudo" vale para o arquivo; projeto e solução pediriam
                    // uma tela para escolher.
                    params["scope"] = "Document".into();
                    "codeAction/resolveFixAll"
                }
                false => "codeAction/resolve",
            };
            let resolved = request(client, method, params).await?;
            serde_json::from_value::<CodeAction>(resolved)?.edit
        }
    };
    edit.map(file_edits).transpose().map(Option::unwrap_or_default)
}

pub(super) fn has_nested(action: &CodeAction) -> bool {
    let nested = action.data.as_ref().and_then(|data| data.get("NestedCodeActions"));
    nested.and_then(Value::as_array).is_some_and(|nested| !nested.is_empty())
}
