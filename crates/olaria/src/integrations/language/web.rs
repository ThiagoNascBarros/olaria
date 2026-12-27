//! CSS, HTML, JavaScript and TypeScript (OLARIA-069): the language servers of VS Code give the
//! editor completions, hover, errors and formatting. Each server starts with the first file of
//! its kind; the first one installs them with `npm`.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, Subscription, Task, WeakEntity, Window,
    component::input::{CompletionProvider, HoverProvider, Rope, RopeExt as _},
};
use lsp_types::{CompletionContext, CompletionResponse, Diagnostic, Hover, TextEdit};
use olaria_core::{
    editing::edits::PositionEdit,
    language::{
        csharp::{path_to_uri, uri_to_path},
        web::{WebServer, WebServers, find_npm, initialize_params},
    },
    protocol::rpc::{Incoming, LspClient},
};
use serde_json::{Value, json};

use super::convert::{position_params, prepare_completions, request, to_position_edit, word_start};
use crate::views::editor::{DocumentEvent, DocumentPanel};

/// One `npm install` at a time, for all servers.
static INSTALLING: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone)]
pub enum WebEvent {
    Log(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebStatus {
    Starting,
    Ready,
    Failed(String),
}

struct Server {
    client: Option<Arc<LspClient>>,
    status: WebStatus,
    _task: Task<()>,
}

struct WebDocument {
    panel: WeakEntity<DocumentPanel>,
    server: WebServer,
    version: i32,
    sent: String,
    _subscriptions: [Subscription; 2],
}

pub struct WebLanguages {
    servers: WebServers,
    root: PathBuf,
    running: HashMap<WebServer, Server>,
    documents: HashMap<PathBuf, WebDocument>,
}

impl EventEmitter<WebEvent> for WebLanguages {}

impl WebLanguages {
    pub fn new(tools_dir: &Path, root: PathBuf) -> Self {
        Self {
            servers: WebServers::new(tools_dir),
            root,
            running: HashMap::new(),
            documents: HashMap::new(),
        }
    }

    pub fn status(&self, server: WebServer) -> Option<&WebStatus> {
        self.running.get(&server).map(|it| &it.status)
    }

    pub fn handles(&self, path: &Path) -> bool {
        self.documents.contains_key(path)
    }

    /// Starts following a web file open in the editor.
    pub fn attach(&mut self, panel: &Entity<DocumentPanel>, cx: &mut Context<Self>) {
        let path = panel.read(cx).document().path().to_path_buf();
        let Some(server) = WebServer::of(&path) else { return };
        let provider = Rc::new(WebProvider { service: cx.weak_entity(), path: path.clone() });
        panel.read(cx).editor().clone().update(cx, |editor, _| {
            let lsp = editor.lsp_mut();
            lsp.completion_provider = Some(provider.clone());
            lsp.hover_provider = Some(provider);
        });
        let subscriptions = [
            cx.subscribe(panel, {
                let path = path.clone();
                move |this, panel, event: &DocumentEvent, cx| {
                    if matches!(event, DocumentEvent::Edited) {
                        let text = panel.read(cx).text(cx).to_string();
                        this.sync(&path, &text);
                    }
                }
            }),
            cx.observe_release(panel, {
                let path = path.clone();
                move |this, _, _| this.detach(&path)
            }),
        ];
        let document = WebDocument {
            panel: panel.downgrade(),
            server,
            version: 1,
            sent: String::new(),
            _subscriptions: subscriptions,
        };
        self.documents.insert(path.clone(), document);
        self.start(server, cx);
        self.send_open(&path, cx);
    }

    fn detach(&mut self, path: &Path) {
        let Some(document) = self.documents.remove(path) else { return };
        if let Some(client) = self.client(document.server) {
            client.notify(
                "textDocument/didClose",
                json!({"textDocument": {"uri": path_to_uri(path)}}),
            );
        }
    }

    fn client(&self, server: WebServer) -> Option<Arc<LspClient>> {
        self.running.get(&server)?.client.clone()
    }

    fn start(&mut self, server: WebServer, cx: &mut Context<Self>) {
        if self.running.contains_key(&server) {
            return;
        }
        let servers = self.servers.clone();
        let root = self.root.clone();
        let (incoming, messages) = async_channel::unbounded();
        let starting = cx.background_spawn(async move {
            install_if_missing(&servers)?;
            let client = LspClient::start(&mut servers.command(server), move |message| {
                incoming.try_send(message).ok();
            })?;
            anyhow::Ok(client)
        });
        let task = cx.spawn(async move |this, cx| {
            let client = match starting.await {
                Ok(client) => Arc::new(client),
                Err(error) => {
                    this.update(cx, |this, cx| this.fail(server, error.to_string(), cx)).ok();
                    return;
                }
            };
            match request(&client, "initialize", initialize_params(server, &root)).await {
                Ok(_) => {
                    client.notify("initialized", json!({}));
                    this.update(cx, |this, cx| this.connected(server, client, cx)).ok();
                }
                Err(error) => {
                    this.update(cx, |this, cx| this.fail(server, error.to_string(), cx)).ok();
                    return;
                }
            }
            while let Ok(message) = messages.recv().await {
                if this.update(cx, |this, cx| this.on_message(server, message, cx)).is_err() {
                    return;
                }
            }
        });
        cx.emit(WebEvent::Log(format!("{}: iniciando o servidor de linguagem...", server.name())));
        let state = Server { client: None, status: WebStatus::Starting, _task: task };
        self.running.insert(server, state);
    }

    fn fail(&mut self, server: WebServer, message: String, cx: &mut Context<Self>) {
        cx.emit(WebEvent::Log(format!("{}: {message}", server.name())));
        if let Some(state) = self.running.get_mut(&server) {
            state.client = None;
            state.status = WebStatus::Failed(message);
        }
        cx.notify();
    }

    fn connected(&mut self, server: WebServer, client: Arc<LspClient>, cx: &mut Context<Self>) {
        if let Some(state) = self.running.get_mut(&server) {
            state.client = Some(client);
            state.status = WebStatus::Ready;
        }
        cx.emit(WebEvent::Log(format!("{}: pronto.", server.name())));
        let paths: Vec<_> = self
            .documents
            .iter()
            .filter(|(_, document)| document.server == server)
            .map(|(path, _)| path.clone())
            .collect();
        for path in paths {
            self.send_open(&path, cx);
        }
        cx.notify();
    }

    fn on_message(&mut self, server: WebServer, message: Incoming, cx: &mut Context<Self>) {
        match message {
            Incoming::Closed => {
                self.fail(server, "o servidor parou de funcionar".to_owned(), cx);
            }
            Incoming::Notification { method, params } => self.on_notification(&method, &params, cx),
            Incoming::Request { id, method, params } => {
                let result = match method.as_str() {
                    // One answer for each item asked: the defaults of each server. The CSS server
                    // stops validating on `null`, so each one gets an empty object.
                    "workspace/configuration" => {
                        let items = params["items"].as_array().map_or(0, Vec::len);
                        Value::Array(vec![json!({}); items])
                    }
                    _ => Value::Null,
                };
                if let Some(client) = self.client(server) {
                    client.respond(id, result);
                }
            }
        }
    }

    fn on_notification(&mut self, method: &str, params: &Value, cx: &mut Context<Self>) {
        if method != "textDocument/publishDiagnostics" {
            return;
        }
        let Some(path) = params["uri"].as_str().and_then(uri_to_path) else { return };
        let Some(panel) = self.documents.get(&path).and_then(|it| it.panel.upgrade()) else {
            return;
        };
        let items: Vec<Diagnostic> =
            serde_json::from_value(params["diagnostics"].clone()).unwrap_or_default();
        panel.update(cx, |panel, cx| panel.set_diagnostics(items, cx));
    }

    fn send_open(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get(path) else { return };
        let Some(client) = self.client(document.server) else { return };
        let Some(panel) = document.panel.upgrade() else { return };
        let text = panel.read(cx).text(cx).to_string();
        let Some(document) = self.documents.get_mut(path) else { return };
        document.sent = text;
        client.notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": path_to_uri(path),
                "languageId": WebServer::language_id(path),
                "version": document.version,
                "text": document.sent,
            }}),
        );
    }

    /// Makes sure the server has this text, before any request about it.
    fn sync(&mut self, path: &Path, text: &str) {
        let Some(document) = self.documents.get(path) else { return };
        let Some(client) = self.client(document.server) else { return };
        let Some(document) = self.documents.get_mut(path) else { return };
        if document.sent == text {
            return;
        }
        document.version += 1;
        document.sent = text.to_owned();
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": path_to_uri(path), "version": document.version},
                "contentChanges": [{"text": text}],
            }),
        );
    }

    /// "Formatar Documento" for a web file.
    pub fn format(
        &mut self,
        panel: &Entity<DocumentPanel>,
        (tab_size, use_tabs): (usize, bool),
        cx: &App,
    ) -> Option<impl Future<Output = Result<Vec<PositionEdit>>> + use<>> {
        let path = panel.read(cx).document().path().to_path_buf();
        let server = self.documents.get(&path)?.server;
        let client = self.client(server)?;
        self.sync(&path, &panel.read(cx).text(cx));
        let pending = request(
            &client,
            "textDocument/formatting",
            json!({
                "textDocument": {"uri": path_to_uri(&path)},
                "options": {"tabSize": tab_size, "insertSpaces": !use_tabs},
            }),
        );
        Some(async move {
            let edits: Option<Vec<TextEdit>> = serde_json::from_value(pending.await?)?;
            Ok(edits.unwrap_or_default().into_iter().map(to_position_edit).collect())
        })
    }
}

fn install_if_missing(servers: &WebServers) -> Result<()> {
    let _one = INSTALLING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if servers.is_installed() {
        return Ok(());
    }
    let npm = find_npm(std::env::var_os("PATH").as_deref()).ok_or_else(|| {
        anyhow::anyhow!("o npm não foi encontrado: instale o Node.js para ter CSS, HTML, JavaScript e TypeScript")
    })?;
    servers.install(&npm)?;
    Ok(())
}

struct WebProvider {
    service: WeakEntity<WebLanguages>,
    path: PathBuf,
}

impl WebProvider {
    fn client(&self, text: &Rope, cx: &mut App) -> Option<Arc<LspClient>> {
        let text = text.to_string();
        self.service
            .update(cx, |service, _| {
                service.sync(&self.path, &text);
                let server = service.documents.get(&self.path)?.server;
                service.client(server)
            })
            .ok()?
    }
}

impl CompletionProvider for WebProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let source = text.to_string();
        let start = word_start(&source, offset);
        let typed = source[start..offset].to_owned();
        let range =
            lsp_types::Range::new(text.offset_to_position(start), text.offset_to_position(offset));
        let Some(client) = self.client(text, cx) else {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        };
        let mut params = position_params(&self.path, text, offset);
        params["context"] = json!({"triggerKind": 1});
        cx.spawn(async move |_| {
            let response = serde_json::from_value::<Option<CompletionResponse>>(
                request(&client, "textDocument/completion", params).await?,
            )?;
            let items = match response {
                Some(CompletionResponse::Array(items)) => items,
                Some(CompletionResponse::List(list)) => list.items,
                None => Vec::new(),
            };
            Ok(CompletionResponse::Array(prepare_completions(items, &typed, range)))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        let mut chars = new_text.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else { return false };
        c.is_alphabetic() || matches!(c, '.' | ':' | '<' | '-' | '#' | '"' | '\'' | '/' | '@')
    }
}

impl HoverProvider for WebProvider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        let Some(client) = self.client(text, cx) else { return Task::ready(Ok(None)) };
        let pending =
            request(&client, "textDocument/hover", position_params(&self.path, text, offset));
        cx.spawn(async move |_| Ok(serde_json::from_value(pending.await?)?))
    }
}
