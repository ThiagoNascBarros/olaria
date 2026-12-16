//! Liga o editor ao servidor do C#: sugestões, navegação, erros e refatoração.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use anyhow::{Result, anyhow};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, SharedString, Subscription, Task,
    WeakEntity, Window,
    component::input::{
        CodeActionProvider, CompletionProvider, DefinitionProvider, EditorState, HoverProvider,
        Rope, RopeExt as _,
    },
    component::{WindowExt as _, notification::Notification},
};
use lsp_types::{
    CodeAction, CompletionContext, CompletionItem, CompletionResponse, Documentation, Hover,
    Location, LocationLink, TextEdit, Uri, WorkspaceEdit,
};
use olaria_core::{
    config::settings::AppDirs,
    dotnet::{Dotnet, solution::Solution},
    editing::edits::PositionEdit,
    language::{
        csharp::{self, RoslynServer, path_to_uri, uri_to_path},
        problem::{Problem, Severity},
    },
    protocol::rpc::{Incoming, LspClient, RpcError},
    support::fuzzy,
};
use serde_json::{Value, json};

use crate::views::editor::{DocumentEvent, DocumentPanel};

const MAX_COMPLETIONS: usize = 100;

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
    /// Último texto que o servidor recebeu.
    sent: SharedString,
    problems: Vec<Problem>,
    refresh: Task<()>,
    _subscriptions: [Subscription; 2],
}

pub struct CSharp {
    client: Option<Arc<LspClient>>,
    status: LanguageStatus,
    documents: HashMap<PathBuf, OpenDocument>,
    _task: Task<()>,
}

impl EventEmitter<LanguageEvent> for CSharp {}

impl CSharp {
    /// Instala o servidor, se preciso, e carrega a solução nele.
    pub fn new(solution: Solution, dotnet: Dotnet, dirs: &AppDirs, cx: &mut Context<Self>) -> Self {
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
                Ok(_) => {
                    client.notify("initialized", json!({}));
                    if let Some((method, params)) = opening {
                        client.notify(method, params);
                    }
                    this.update(cx, |this, cx| this.connected(client, cx)).ok();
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
            _task: task,
        }
    }

    pub fn status(&self) -> &LanguageStatus {
        &self.status
    }

    pub fn problems(&self) -> impl Iterator<Item = &Problem> {
        self.documents.values().flat_map(|document| &document.problems)
    }

    /// Texto atual dos arquivos acompanhados, para conferir antes de aplicar uma resposta.
    pub fn open_texts(&self, cx: &App) -> OpenTexts {
        let panels =
            self.documents.iter().filter_map(|(path, open)| Some((path, open.panel.upgrade()?)));
        panels.map(|(path, panel)| (path.clone(), panel.read(cx).text(cx))).collect()
    }

    /// Se os erros deste arquivo já vêm do servidor, ao vivo.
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
                let result = match method.as_str() {
                    // Sem preferência para nenhum dos itens: vale o padrão do servidor.
                    "workspace/configuration" => {
                        let items = params["items"].as_array().map_or(0, Vec::len);
                        json!(vec![Value::Null; items])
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
                // Também é este pedido que faz o servidor dar sugestões completas.
                self.refresh_all(cx);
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

    /// Passa a acompanhar um arquivo C# aberto no editor.
    pub fn attach(&mut self, panel: &Entity<DocumentPanel>, cx: &mut Context<Self>) {
        let path = panel.read(cx).document().path().to_path_buf();
        if path.extension().is_none_or(|extension| extension != "cs") {
            return;
        }
        let provider = Rc::new(Provider { service: cx.weak_entity(), path: path.clone() });
        let show_document = panel.downgrade();
        panel.read(cx).editor().clone().update(cx, |editor, _| {
            let lsp = editor.lsp_mut();
            lsp.completion_provider = Some(provider.clone());
            lsp.hover_provider = Some(provider.clone());
            lsp.definition_provider = Some(provider.clone());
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
        let subscriptions = [
            cx.subscribe(panel, {
                let path = path.clone();
                move |this, panel, event: &DocumentEvent, cx| {
                    if matches!(event, DocumentEvent::Edited) {
                        this.on_edited(&path, &panel, cx);
                    }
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
            _subscriptions: subscriptions,
        };
        self.documents.insert(path.clone(), document);
        self.send_open(&path, cx);
    }

    fn detach(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.documents.remove(path).is_some() {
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
                "languageId": "csharp",
                "version": document.version,
                "text": document.sent.as_ref(),
            }}),
        );
        self.schedule_refresh(path, Duration::ZERO, cx);
    }

    /// Garante que o servidor conhece este texto. Precisa vir antes de qualquer pedido sobre ele.
    fn sync(&mut self, path: &Path, text: &str) {
        let Some(document) = self.documents.get_mut(path) else { return };
        if *document.sent == *text {
            return;
        }
        document.version += 1;
        document.sent = text.to_owned().into();
        if let Some(client) = &self.client {
            // shortcut: manda o texto inteiro a cada mudança; trocar por mudanças parciais se
            // arquivos de muitos megabytes ficarem lentos.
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
        self.sync(path, &panel.read(cx).text(cx));
        self.schedule_refresh(path, Duration::from_millis(500), cx);
    }

    fn refresh_all(&mut self, cx: &mut Context<Self>) {
        for path in self.documents.keys().cloned().collect::<Vec<_>>() {
            self.schedule_refresh(&path, Duration::from_millis(50), cx);
        }
    }

    /// Pede os erros do arquivo depois de `delay`. Um pedido novo cancela o anterior.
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
        // Dicas, como "pode ser simplificado", viram ações rápidas e não entram na lista.
        items.retain(|item| {
            item.severity
                .is_some_and(|severity| severity <= lsp_types::DiagnosticSeverity::INFORMATION)
        });
        document.problems = items.iter().map(|item| to_problem(path, item)).collect();
        if let Some(panel) = document.panel.upgrade() {
            panel.update(cx, |panel, cx| panel.set_diagnostics(items, cx));
        }
        cx.emit(LanguageEvent::Problems);
    }

    /// Faz um pedido sobre a posição do cursor. `None` se o servidor não estiver disponível.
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

    /// Muda o nome do símbolo no cursor em toda a solução. Devolve as trocas por arquivo.
    pub fn rename(
        &self,
        panel: &Entity<DocumentPanel>,
        new_name: String,
        cx: &App,
    ) -> Option<impl Future<Output = Result<FileEdits>> + use<>> {
        let extra = json!({"newName": new_name});
        let request = self.at_cursor("textDocument/rename", panel, extra, cx)?;
        Some(async move {
            let result = request.await?;
            if result.is_null() {
                return Err(anyhow!("Não há nada para renomear no cursor."));
            }
            file_edits(serde_json::from_value(result)?)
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

pub type FileEdits = Vec<(PathBuf, Vec<PositionEdit>)>;

/// Texto de cada arquivo aberto quando um pedido foi feito. As posições da resposta só valem
/// para ele.
pub type OpenTexts = HashMap<PathBuf, SharedString>;

fn request(
    client: &LspClient,
    method: &str,
    params: Value,
) -> impl Future<Output = Result<Value, RpcError>> + use<> {
    let (sender, receiver) = async_channel::bounded(1);
    client.request(method, params, move |result| {
        sender.try_send(result).ok();
    });
    async move { receiver.recv().await.unwrap_or(Err(RpcError::Closed)) }
}

fn position_params(path: &Path, text: &Rope, offset: usize) -> Value {
    json!({
        "textDocument": {"uri": path_to_uri(path)},
        "position": utf16_position(text, offset),
    })
}

/// O editor conta colunas em caracteres, e o servidor em unidades UTF-16.
fn utf16_position(text: &Rope, offset: usize) -> lsp_types::Position {
    let position = text.offset_to_position(offset);
    let line = text.slice_line(position.line as usize).to_string();
    let units = line.chars().take(position.character as usize).map(char::len_utf16).sum::<usize>();
    lsp_types::Position::new(position.line, units as u32)
}

fn to_problem(path: &Path, item: &lsp_types::Diagnostic) -> Problem {
    use lsp_types::{DiagnosticSeverity, NumberOrString};
    Problem {
        severity: match item.severity {
            Some(DiagnosticSeverity::ERROR) => Severity::Error,
            Some(DiagnosticSeverity::WARNING) => Severity::Warning,
            _ => Severity::Info,
        },
        code: match &item.code {
            Some(NumberOrString::String(code)) => code.clone(),
            Some(NumberOrString::Number(code)) => code.to_string(),
            None => String::new(),
        },
        message: item.message.clone(),
        path: path.to_path_buf(),
        position: (item.range.start.line, item.range.start.character),
    }
}

fn to_position_edit(edit: TextEdit) -> PositionEdit {
    let (start, end) = (edit.range.start, edit.range.end);
    PositionEdit {
        range: (start.line, start.character)..(end.line, end.character),
        new_text: edit.new_text,
    }
}

/// Trocas por arquivo. Um arquivo que ainda não existe deve ser criado com elas.
///
/// Recusa o que não sabe fazer por inteiro: aplicar só uma parte poderia apagar código.
fn file_edits(edit: WorkspaceEdit) -> Result<FileEdits> {
    use lsp_types::{DocumentChangeOperation, DocumentChanges, OneOf, ResourceOp};
    let mut files: FileEdits = Vec::new();
    let mut add = |uri: &Uri, edits: Vec<TextEdit>| {
        if let Some(path) = uri_to_path(uri.as_str()) {
            files.push((path, edits.into_iter().map(to_position_edit).collect()));
        }
    };
    for (uri, edits) in edit.changes.unwrap_or_default() {
        add(&uri, edits);
    }
    let documents = match edit.document_changes {
        Some(DocumentChanges::Edits(edits)) => edits,
        Some(DocumentChanges::Operations(operations)) => {
            let mut edits = Vec::new();
            for operation in operations {
                match operation {
                    DocumentChangeOperation::Edit(edit) => edits.push(edit),
                    DocumentChangeOperation::Op(ResourceOp::Create(_)) => {}
                    DocumentChangeOperation::Op(_) => {
                        anyhow::bail!(
                            "ela renomeia ou exclui arquivos, o que ainda não é possível"
                        );
                    }
                }
            }
            edits
        }
        None => Vec::new(),
    };
    for document in documents {
        let edits = document.edits.into_iter().map(|edit| match edit {
            OneOf::Left(edit) => edit,
            OneOf::Right(annotated) => annotated.text_edit,
        });
        add(&document.text_document.uri, edits.collect());
    }
    Ok(files)
}

/// Começo da palavra que termina em `offset`.
fn word_start(text: &str, offset: usize) -> usize {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '@';
    offset
        - text[..offset]
            .chars()
            .rev()
            .take_while(|c| is_word(*c))
            .map(char::len_utf8)
            .sum::<usize>()
}

/// Filtra pelo que foi digitado e deixa cada item pronto para o editor inserir.
fn prepare_completions(
    items: Vec<CompletionItem>,
    typed: &str,
    range: lsp_types::Range,
) -> Vec<CompletionItem> {
    let mut items: Vec<_> = if typed.is_empty() {
        let mut items = items;
        items.sort_by(|a, b| {
            let key = |item: &CompletionItem| item.sort_text.clone().unwrap_or(item.label.clone());
            key(a).cmp(&key(b))
        });
        items
    } else {
        let text = |item: &CompletionItem| item.label.len();
        let mut scored: Vec<_> = items
            .into_iter()
            .filter_map(|item| Some((fuzzy::score(typed, &item.label)?, item)))
            .collect();
        scored.sort_by(|(a, left), (b, right)| {
            b.cmp(a).then(text(left).cmp(&text(right))).then(left.label.cmp(&right.label))
        });
        scored.into_iter().map(|(_, item)| item).collect()
    };
    items.truncate(MAX_COMPLETIONS);
    for item in &mut items {
        // Sem um trecho explícito, o editor trocaria também o ponto que abriu a lista.
        if item.text_edit.is_none() {
            let new_text = item.insert_text.clone().unwrap_or_else(|| item.label.clone());
            item.text_edit = Some(TextEdit { range, new_text }.into());
        }
    }
    items
}

struct Provider {
    service: WeakEntity<CSharp>,
    path: PathBuf,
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
async fn resolve(client: &LspClient, action: CodeAction) -> Result<FileEdits> {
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

fn has_nested(action: &CodeAction) -> bool {
    let nested = action.data.as_ref().and_then(|data| data.get("NestedCodeActions"));
    nested.and_then(Value::as_array).is_some_and(|nested| !nested.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(items: &[&str], typed: &str) -> Vec<String> {
        let items = items
            .iter()
            .map(|label| CompletionItem { label: (*label).into(), ..Default::default() });
        let prepared = prepare_completions(items.collect(), typed, Default::default());
        assert!(prepared.iter().all(|item| item.text_edit.is_some()));
        prepared.into_iter().map(|item| item.label).collect()
    }

    #[test]
    fn completions_are_filtered_by_what_was_typed() {
        let items = ["AddRange", "Clear", "Add", "IndexOf"];
        assert_eq!(labels(&items, "add"), ["Add", "AddRange"]);
        assert_eq!(labels(&items, ""), ["Add", "AddRange", "Clear", "IndexOf"]);
    }

    #[test]
    fn word_start_stops_at_punctuation() {
        assert_eq!(word_start("lista.Ad", 8), 6);
        assert_eq!(word_start("lista.", 6), 6);
        assert_eq!(word_start("ação", "ação".len()), 0);
    }

    #[test]
    fn columns_are_sent_in_utf16() {
        let text = Rope::from("a\n😀b");
        assert_eq!(utf16_position(&text, text.len()), lsp_types::Position::new(1, 3));
    }
}
