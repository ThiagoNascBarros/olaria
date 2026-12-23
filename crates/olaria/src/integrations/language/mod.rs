//! Connects the editor to the C# server: completions, navigation, errors and refactoring.

mod cleanup;
mod convert;
mod insight;
mod lens;
mod library;
mod navigate;
mod provider;
mod razor;
mod refactor;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, anyhow};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, SharedString, Subscription, Task,
    WeakEntity,
};
use lsp_types::{Location, TextEdit};
use olaria_core::{
    config::settings::AppDirs,
    dotnet::{Dotnet, solution::Solution, types::type_name_position},
    editing::edits::PositionEdit,
    language::{
        csharp::{self, RoslynServer, path_to_uri, uri_to_path},
        edit_plan::{Operation, operations},
        options::LanguageOptions,
        problem::Problem,
        razor::{LANGUAGE_ID, is_razor},
    },
    navigation::{Symbol, symbols},
    protocol::rpc::{Incoming, LspClient, RpcError},
};
use serde_json::{Value, json};

use crate::views::editor::{DocumentEvent, DocumentPanel};
pub use cleanup::Source;
use convert::{position_params, request, to_position_edit, to_problem};
use insight::{Insight, with_code_link};
pub use navigate::Destination;
use provider::Provider;
use razor::{Holes, Razor};
pub use refactor::plan;

const MAX_COMPLETIONS: usize = 100;
/// How long renaming a file waits for the server to say which references change.
const WILL_RENAME_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanguageStatus {
    Installing,
    Loading,
    Ready,
    Failed(SharedString),
}

#[derive(Debug, Clone)]
pub enum LanguageEvent {
    Problems,
    Log(String),
    NeedsRestore(Vec<PathBuf>),
}

struct OpenDocument {
    panel: WeakEntity<DocumentPanel>,
    version: i32,
    /// Last text the server received.
    sent: SharedString,
    problems: Vec<Problem>,
    refresh: Task<()>,
    holes: Holes,
    _subscriptions: [Subscription; 2],
}

pub struct CSharp {
    client: Option<Arc<LspClient>>,
    status: LanguageStatus,
    documents: HashMap<PathBuf, OpenDocument>,
    /// The file whose text at the server is, for a moment, that of a refactoring under way.
    drafting: Option<PathBuf>,
    insight: Insight,
    razor: Razor,
    _task: Task<()>,
}

impl EventEmitter<LanguageEvent> for CSharp {}

impl CSharp {
    /// Installs the server if needed and loads the solution into it.
    pub fn new(
        solution: Solution,
        dotnet: Dotnet,
        dirs: &AppDirs,
        options: LanguageOptions,
        cx: &mut Context<Self>,
    ) -> Self {
        let server = RoslynServer::new(&dirs.tools_dir());
        let installed = server.is_installed();
        let state = dirs.state.clone();
        let (log, log_lines) = async_channel::unbounded();
        let (incoming, messages) = async_channel::unbounded();

        let starting = cx.background_spawn({
            let solution = solution.clone();
            async move {
                if !installed {
                    log.try_send("Instalando o suporte a C#...".to_owned()).ok();
                    server.install(&dotnet, &|line| {
                        log.try_send(line).ok();
                    })?;
                }
                let logs = csharp::log_dir(&state)?;
                let client =
                    LspClient::start(&mut server.command(&dotnet, &logs), move |message| {
                        incoming.try_send(message).ok();
                    })?;
                let opening = csharp::open_notification(&solution);
                anyhow::Ok((client, opening))
            }
        });
        let task = cx.spawn(async move |this, cx| {
            while let Ok(line) = log_lines.recv().await {
                this.update(cx, |_, cx| cx.emit(LanguageEvent::Log(line))).ok();
            }
            let (client, opening) = match starting.await {
                Ok(started) => started,
                Err(error) => {
                    this.update(cx, |this, cx| this.fail(error.to_string(), cx)).ok();
                    return;
                }
            };
            let client = Arc::new(client);
            let initializing =
                request(&client, "initialize", csharp::initialize_params(&solution.root));
            match initializing.await {
                Ok(initialized) => {
                    client.notify("initialized", json!({}));
                    if let Some((method, params)) = opening {
                        client.notify(method, params);
                    }
                    this.update(cx, |this, cx| {
                        this.insight.connected(&initialized);
                        this.connected(client, cx);
                    })
                    .ok();
                }
                Err(error) => {
                    this.update(cx, |this, cx| this.fail(error.to_string(), cx)).ok();
                    return;
                }
            }
            while let Ok(message) = messages.recv().await {
                if this.update(cx, |this, cx| this.on_message(message, cx)).is_err() {
                    return;
                }
            }
        });
        Self {
            client: None,
            status: if installed { LanguageStatus::Loading } else { LanguageStatus::Installing },
            documents: HashMap::new(),
            drafting: None,
            insight: Insight::new(options),
            razor: Razor::default(),
            _task: task,
        }
    }

    pub fn status(&self) -> &LanguageStatus {
        &self.status
    }

    pub fn problems(&self) -> impl Iterator<Item = &Problem> {
        self.documents.values().flat_map(|document| &document.problems)
    }

    /// Current text of the tracked files, to check before applying a response.
    pub fn open_texts(&self, cx: &App) -> OpenTexts {
        let panels =
            self.documents.iter().filter_map(|(path, open)| Some((path, open.panel.upgrade()?)));
        panels.map(|(path, panel)| (path.clone(), panel.read(cx).text(cx))).collect()
    }

    /// Whether this file's errors already come live from the server.
    pub fn covers(&self, path: &Path) -> bool {
        self.status == LanguageStatus::Ready && self.documents.contains_key(path)
    }

    fn fail(&mut self, message: String, cx: &mut Context<Self>) {
        cx.emit(LanguageEvent::Log(format!("C#: {message}")));
        self.client = None;
        self.status = LanguageStatus::Failed(message.into());
        cx.notify();
    }

    fn connected(&mut self, client: Arc<LspClient>, cx: &mut Context<Self>) {
        self.client = Some(client);
        self.status = LanguageStatus::Loading;
        for path in self.documents.keys().cloned().collect::<Vec<_>>() {
            self.send_open(&path, cx);
        }
        cx.notify();
    }

    fn on_message(&mut self, message: Incoming, cx: &mut Context<Self>) {
        match message {
            Incoming::Closed => self.fail("o servidor de C# parou de funcionar".to_owned(), cx),
            Incoming::Notification { method, params } => self.on_notification(&method, &params, cx),
            Incoming::Request { id, method, params } => {
                let about_razor = self.razor.answer(&method, &params);
                let result = match method.as_str() {
                    _ if about_razor.is_some() => about_razor.unwrap_or_default(),
                    "workspace/configuration" => self.insight.configuration(&params),
                    "workspace/codeLens/refresh" => {
                        self.refresh_lenses(cx);
                        Value::Null
                    }
                    "workspace/inlayHint/refresh" => {
                        self.refresh_hints(cx);
                        Value::Null
                    }
                    "workspace/semanticTokens/refresh" => {
                        self.refresh_colors(cx);
                        Value::Null
                    }
                    "workspace/diagnostic/refresh" => {
                        self.refresh_all(cx);
                        Value::Null
                    }
                    _ => {
                        self.on_notification(&method, &params, cx);
                        Value::Null
                    }
                };
                if let Some(client) = &self.client {
                    client.respond(id, result);
                }
            }
        }
    }

    fn on_notification(&mut self, method: &str, params: &Value, cx: &mut Context<Self>) {
        match method {
            "workspace/projectInitializationComplete" => {
                self.status = LanguageStatus::Ready;
                // This request is also what makes the server return full completions.
                self.refresh_all(cx);
                self.refresh_lenses(cx);
                cx.notify();
            }
            "workspace/_roslyn_projectNeedsRestore" => {
                let paths = params["projectFilePaths"].as_array().into_iter().flatten();
                let paths = paths.filter_map(Value::as_str).map(PathBuf::from).collect();
                cx.emit(LanguageEvent::NeedsRestore(paths));
            }
            _ => {}
        }
    }

    /// Lets an editor of C# or Razor ask the server. Its file does not have to be open, and nothing is tracked.
    pub fn provide(&mut self, panel: &Entity<DocumentPanel>, cx: &mut Context<Self>) -> bool {
        self.connect(panel, Holes::default(), cx)
    }

    fn connect(
        &mut self,
        panel: &Entity<DocumentPanel>,
        holes: Holes,
        cx: &mut Context<Self>,
    ) -> bool {
        let path = panel.read(cx).document().path().to_path_buf();
        if path.extension().is_none_or(|extension| extension != "cs") && !is_razor(&path) {
            return false;
        }
        let provider = Rc::new(Provider { service: cx.weak_entity(), path, holes });
        let show_document = panel.downgrade();
        panel.update(cx, |panel, cx| {
            panel.set_reference_source(Some(provider.clone()));
            panel.set_signature_source(Some(provider.clone()));
            panel.set_semantic_source(Some(provider.clone()), cx);
            panel.set_refactoring_source(Some(provider.clone()));
            let service = provider.service.clone();
            panel.set_navigable(Rc::new(move |cx| {
                service.read_with(cx, |service, _| service.is_ready()).unwrap_or_default()
            }));
        });
        panel.read(cx).editor().clone().update(cx, |editor, _| {
            let lsp = editor.lsp_mut();
            lsp.completion_provider = Some(provider.clone());
            lsp.hover_provider = Some(provider.clone());
            lsp.definition_provider = Some(provider.clone());
            lsp.inlay_hint_provider = Some(provider.clone());
            lsp.code_action_providers = vec![provider];
            lsp.show_document = Some(Rc::new(move |params, _, cx| {
                let Some(path) = uri_to_path(params.uri.as_str()) else { return false };
                let start = params.selection.map(|range| range.start).unwrap_or_default();
                show_document
                    .update(cx, |_, cx| {
                        cx.emit(DocumentEvent::Open(path, (start.line, start.character)));
                    })
                    .is_ok()
            }));
        });
        true
    }

    /// Starts tracking a C# file open in the editor.
    pub fn attach(&mut self, panel: &Entity<DocumentPanel>, cx: &mut Context<Self>) {
        let holes = Holes::default();
        if !self.connect(panel, holes.clone(), cx) {
            return;
        }
        let path = panel.read(cx).document().path().to_path_buf();
        let lenses = Rc::new(lens::Lenses { service: cx.weak_entity(), path: path.clone() });
        // The options are here, and this service is being updated.
        let options = self.insight.lens_options();
        panel.update(cx, |panel, cx| panel.set_lens_source(Some(lenses), options, cx));
        let subscriptions = [
            cx.subscribe(panel, {
                let path = path.clone();
                move |this, panel, event: &DocumentEvent, cx| match event {
                    DocumentEvent::Edited => this.on_edited(&path, &panel, cx),
                    DocumentEvent::HoldHints(held) => this.hold_hints(*held, cx),
                    _ => {}
                }
            }),
            cx.observe_release(panel, {
                let path = path.clone();
                move |this, _, cx| this.detach(&path, cx)
            }),
        ];
        let document = OpenDocument {
            panel: panel.downgrade(),
            version: 1,
            sent: SharedString::default(),
            problems: Vec::new(),
            refresh: Task::ready(()),
            holes,
            _subscriptions: subscriptions,
        };
        self.documents.insert(path.clone(), document);
        self.send_open(&path, cx);
    }

    fn detach(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.documents.remove(path).is_some() {
            self.razor.close(path);
            if let Some(client) = &self.client {
                let uri = path_to_uri(path);
                client.notify("textDocument/didClose", json!({"textDocument": {"uri": uri}}));
            }
            cx.emit(LanguageEvent::Problems);
        }
    }

    fn send_open(&mut self, path: &Path, cx: &mut Context<Self>) {
        let (Some(client), Some(document)) = (&self.client, self.documents.get_mut(path)) else {
            return;
        };
        let Some(panel) = document.panel.upgrade() else { return };
        document.sent = panel.read(cx).text(cx);
        client.notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": path_to_uri(path),
                "languageId": if is_razor(path) { LANGUAGE_ID } else { "csharp" },
                "version": document.version,
                "text": document.sent.as_ref(),
            }}),
        );
        self.schedule_refresh(path, Duration::ZERO, cx);
    }

    /// Makes sure the server knows this text. Must come before any request about it.
    fn sync(&mut self, path: &Path, text: &str) {
        // Late requests, such as the colors, must not take the draft away; it ends with a sync.
        if self.drafting.as_deref() != Some(path) {
            self.send(path, text);
        }
    }

    fn send(&mut self, path: &Path, text: &str) {
        let Some(document) = self.documents.get_mut(path) else { return };
        if *document.sent == *text {
            return;
        }
        document.version += 1;
        document.sent = text.to_owned().into();
        if let Some(client) = &self.client {
            // shortcut: sends the whole text on every change; switch to partial changes if
            // files of many megabytes become slow.
            client.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": {"uri": path_to_uri(path), "version": document.version},
                    "contentChanges": [{"text": text}],
                }),
            );
        }
    }

    fn on_edited(&mut self, path: &Path, panel: &Entity<DocumentPanel>, cx: &mut Context<Self>) {
        let text = panel.read(cx).text(cx);
        if let Some(document) = self.documents.get(path) {
            let editor = panel.read(cx).editor().clone();
            let cursor = editor.read(cx).cursor();
            if let Some(back) = document.holes.after_edit(&document.sent, &text, cursor) {
                razor::move_back(editor, back, cx);
            }
        }
        self.sync(path, &text);
        self.schedule_refresh(path, Duration::from_millis(500), cx);
    }

    /// Asks for the errors of the open files again.
    pub fn refresh_all(&mut self, cx: &mut Context<Self>) {
        for path in self.documents.keys().cloned().collect::<Vec<_>>() {
            self.schedule_refresh(&path, Duration::from_millis(50), cx);
        }
    }

    /// Requests the file's errors after `delay`. A new request cancels the previous one.
    fn schedule_refresh(&mut self, path: &Path, delay: Duration, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let Some(document) = self.documents.get_mut(path) else { return };
        let (path, version) = (path.to_path_buf(), document.version);
        let timer = cx.background_executor().timer(delay);
        document.refresh = cx.spawn(async move |this, cx| {
            timer.await;
            let params = json!({"textDocument": {"uri": path_to_uri(&path)}});
            let Ok(report) = request(&client, "textDocument/diagnostic", params).await else {
                return;
            };
            let Some(items) = report.get("items").cloned() else { return };
            let Ok(items) = serde_json::from_value::<Vec<lsp_types::Diagnostic>>(items) else {
                return;
            };
            this.update(cx, |this, cx| this.set_diagnostics(&path, version, items, cx)).ok();
        });
    }

    fn set_diagnostics(
        &mut self,
        path: &Path,
        version: i32,
        mut items: Vec<lsp_types::Diagnostic>,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.get_mut(path) else { return };
        if document.version != version {
            return;
        }
        // Hints, such as "can be simplified", become quick actions and stay out of the list.
        items.retain(|item| {
            item.severity
                .is_some_and(|severity| severity <= lsp_types::DiagnosticSeverity::INFORMATION)
        });
        document.problems = items.iter().map(|item| to_problem(path, item)).collect();
        if let Some(panel) = document.panel.upgrade() {
            let items = items.into_iter().map(with_code_link).collect();
            panel.update(cx, |panel, cx| {
                panel.set_diagnostics(items, cx);
                // Until it checks the file, Roslyn does not tell the project's own types apart, and
                // has no hints for calls to them.
                panel.refresh_semantic(cx);
                panel.editor().clone().update(cx, |editor, cx| editor.refresh(cx));
            });
        }
        cx.emit(LanguageEvent::Problems);
    }

    /// Makes a request about the cursor position. `None` if the server is not available.
    fn at_cursor(
        &self,
        method: &'static str,
        panel: &Entity<DocumentPanel>,
        extra: Value,
        cx: &App,
    ) -> Option<impl Future<Output = Result<Value, RpcError>> + use<>> {
        let client = self.client.as_ref()?;
        let panel = panel.read(cx);
        let editor = panel.editor().read(cx);
        let mut params = position_params(panel.document().path(), editor.text(), editor.cursor());
        if let (Value::Object(params), Value::Object(extra)) = (&mut params, extra) {
            params.extend(extra);
        }
        Some(request(client, method, params))
    }

    /// Tells the server about files the tree created, so it compiles them right away.
    pub fn did_create_files(&self, paths: &[PathBuf]) {
        self.notify("workspace/didCreateFiles", csharp::files_params(paths));
    }

    /// Tells the server that files changed outside it, such as a project file the properties tab
    /// wrote, so it reloads the project.
    pub fn did_change_files(&self, paths: &[PathBuf]) {
        self.notify("workspace/didChangeWatchedFiles", csharp::changed_files_params(paths));
    }

    pub fn did_delete_files(&self, paths: &[PathBuf]) {
        self.notify("workspace/didDeleteFiles", csharp::files_params(paths));
    }

    pub fn did_rename_files(&self, renames: &[(PathBuf, PathBuf)]) {
        self.notify("workspace/didRenameFiles", csharp::rename_files_params(renames));
    }

    /// Asks the server what renaming a file changes in the code: the type with its name and the
    /// references to it. `text` is the file's current text. Fails if the server is not ready or
    /// takes longer than 10 seconds.
    ///
    /// First `workspace/willRenameFiles`; Roslyn answers it empty, so then a rename of the type at
    /// its declaration, which is what Visual Studio does.
    pub fn will_rename_files(
        &self,
        from: &Path,
        to: &Path,
        text: &str,
        cx: &App,
    ) -> Option<impl Future<Output = Result<FileEdits>> + use<>> {
        let client = self.client.clone().filter(|_| self.status == LanguageStatus::Ready)?;
        let (old_type, new_type) = (from.file_stem()?, to.file_stem()?);
        let (old_type, new_type) = (old_type.to_string_lossy(), new_type.to_string_lossy());
        let rename_type = type_name_position(text, &old_type).map(|(line, character)| {
            json!({
                "textDocument": {"uri": path_to_uri(from)},
                "position": {"line": line, "character": character},
                "newName": new_type,
            })
        });
        let params = csharp::rename_files_params(&[(from.to_path_buf(), to.to_path_buf())]);
        let asking = async move {
            // The files that go along with a page are renamed by the tree.
            let edits = request(&client, "workspace/willRenameFiles", params).await?;
            let edits = file_edits(&edits)?;
            if !edits.is_empty() {
                return Ok(edits);
            }
            let Some(rename_type) = rename_type else { return Ok(edits) };
            file_edits(&request(&client, "textDocument/rename", rename_type).await?)
        };
        let timer = cx.background_executor().timer(WILL_RENAME_TIMEOUT);
        let (sender, receiver) = async_channel::bounded(1);
        let answered = sender.clone();
        cx.background_spawn(async move {
            answered.try_send(Some(asking.await)).ok();
        })
        .detach();
        cx.background_spawn(async move {
            timer.await;
            sender.try_send(None).ok();
        })
        .detach();
        Some(async move {
            receiver
                .recv()
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| Err(anyhow!("O C# não respondeu a tempo.")))
        })
    }

    /// Follows open files that were renamed: the server forgets the old path and opens the new.
    pub fn follow_rename(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let moved: Vec<(PathBuf, WeakEntity<DocumentPanel>)> = self
            .documents
            .iter()
            .filter(|(path, _)| olaria_core::files::remap(path, from, to).is_some())
            .map(|(path, open)| (path.clone(), open.panel.clone()))
            .collect();
        for (path, panel) in moved {
            self.detach(&path, cx);
            if let Some(panel) = panel.upgrade() {
                self.attach(&panel, cx);
            }
        }
    }

    fn notify(&self, method: &'static str, params: Value) {
        if let Some(client) = &self.client {
            client.notify(method, params);
        }
    }

    /// Renames the symbol under the cursor across the whole solution. A component takes its files
    /// along.
    pub fn rename(
        &self,
        panel: &Entity<DocumentPanel>,
        new_name: String,
        cx: &App,
    ) -> Option<impl Future<Output = Result<Vec<Operation>>> + use<>> {
        let extra = json!({"newName": new_name});
        let request = self.at_cursor("textDocument/rename", panel, extra, cx)?;
        Some(async move {
            let result = request.await?;
            if result.is_null() {
                return Err(anyhow!("Não há nada para renomear no cursor."));
            }
            Ok(operations(&result)?)
        })
    }

    pub fn references(
        &self,
        panel: &Entity<DocumentPanel>,
        cx: &App,
    ) -> Option<impl Future<Output = Result<Vec<Location>>> + use<>> {
        let extra = json!({"context": {"includeDeclaration": true}});
        let request = self.at_cursor("textDocument/references", panel, extra, cx)?;
        Some(
            async move { Ok(serde_json::from_value::<Option<_>>(request.await?)?.unwrap_or_default()) },
        )
    }

    pub fn format(
        &self,
        panel: &Entity<DocumentPanel>,
        (tab_size, use_tabs): (usize, bool),
        cx: &App,
    ) -> Option<impl Future<Output = Result<Vec<PositionEdit>>> + use<>> {
        let client = self.client.as_ref()?;
        let uri = path_to_uri(panel.read(cx).document().path());
        let request = request(
            client,
            "textDocument/formatting",
            json!({
                "textDocument": {"uri": uri},
                "options": {"tabSize": tab_size, "insertSpaces": !use_tabs},
            }),
        );
        Some(async move {
            let edits: Option<Vec<TextEdit>> = serde_json::from_value(request.await?)?;
            Ok(edits.unwrap_or_default().into_iter().map(to_position_edit).collect())
        })
    }
}

impl CSharp {
    /// Types and members of the solution whose name looks like `text` (`workspace/symbol`).
    /// Dropping the future before the answer cancels the request.
    pub fn workspace_symbols(
        &self,
        text: &str,
    ) -> Option<impl Future<Output = Result<Vec<Symbol>>> + use<>> {
        let client = self.client.clone().filter(|_| self.status == LanguageStatus::Ready)?;
        let request = cancellable(client, "workspace/symbol", json!({"query": text}));
        Some(async move { Ok(symbols::from_workspace_symbols(&request.await?)) })
    }

    /// Types and members of one open file (`textDocument/documentSymbol`).
    pub fn document_symbols(
        &self,
        path: &Path,
    ) -> Option<impl Future<Output = Result<Vec<Symbol>>> + use<>> {
        let client = self.client.clone().filter(|_| self.status == LanguageStatus::Ready)?;
        if !self.documents.contains_key(path) {
            return None;
        }
        let params = json!({"textDocument": {"uri": path_to_uri(path)}});
        let request = cancellable(client, "textDocument/documentSymbol", params);
        let path = path.to_path_buf();
        Some(async move { Ok(symbols::from_document_symbols(&request.await?, &path)) })
    }
}

/// Sends `$/cancelRequest` if the request is dropped before its answer.
struct CancelOnDrop {
    client: Arc<LspClient>,
    id: i64,
    answered: Arc<AtomicBool>,
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if !self.answered.load(Ordering::Relaxed) {
            self.client.notify("$/cancelRequest", json!({"id": self.id}));
        }
    }
}

/// A request that a newer one can replace: typing fast in "Ir para Tudo" cancels the old ones.
fn cancellable(
    client: Arc<LspClient>,
    method: &str,
    params: Value,
) -> impl Future<Output = Result<Value, RpcError>> + use<> {
    let (sender, receiver) = async_channel::bounded(1);
    let answered = Arc::new(AtomicBool::new(false));
    let id = client.request(method, params, {
        let answered = answered.clone();
        move |result| {
            answered.store(true, Ordering::Relaxed);
            sender.try_send(result).ok();
        }
    });
    let guard = CancelOnDrop { client, id, answered };
    async move {
        let _guard = guard;
        receiver.recv().await.unwrap_or(Err(RpcError::Closed))
    }
}

pub type FileEdits = Vec<(PathBuf, Vec<PositionEdit>)>;

/// Only the edits of a `WorkspaceEdit`, per file.
fn file_edits(edit: &Value) -> Result<FileEdits> {
    let edits = operations(edit)?.into_iter().filter_map(|operation| match operation {
        Operation::Edit(path, edits) => Some((path, edits)),
        Operation::Create(_) | Operation::Rename(..) => None,
    });
    Ok(edits.collect())
}

/// Text of each open file when a request was made. The response positions are only valid
/// for it.
pub type OpenTexts = HashMap<PathBuf, SharedString>;
