//! Sessão de depuração: pontos de interrupção, programa parado, variáveis e pilha.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    App, Context, Entity, EventEmitter, SharedString, Task, WeakEntity, Window,
    assets::IconNamed as _,
    component::input::{
        HoverProvider, InlayHintProvider, InputEvent, LineDecoration, LineDecorationProvider, Rope,
        RopeExt as _,
    },
};
use lsp_types::{Hover, HoverContents, InlayHint, InlayHintLabel, MarkupContent, MarkupKind};
use olaria_core::{
    config::settings::AppDirs,
    debug::{
        breakpoint::{Breakpoint, line_after_edit},
        dap::{DapClient, DapEvent, Launch, Netcoredbg},
    },
    protocol::rpc::RpcError,
};
use serde_json::{Value, json};

use crate::{assets::AppIcon, theme::accents, views::editor::DocumentPanel};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebuggerEvent {
    /// O programa parou, ou outro ponto da pilha foi escolhido.
    ShowCode(PathBuf, (u32, u32)),
    /// O programa parou por si: num ponto, num passo ou numa exceção.
    Stopped,
    Log(String),
    Ended(SharedString),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub id: i64,
    pub name: String,
    /// Arquivo e linha, a partir de 0. `None` em código sem fonte.
    pub source: Option<(PathBuf, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub kind: String,
    /// Diferente de zero quando há campos dentro.
    pub reference: i64,
}

/// Uma linha da árvore de variáveis, já na ordem de exibição.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableRow {
    pub variable: Variable,
    pub depth: usize,
    /// Caminho desde a raiz, que continua valendo na próxima parada.
    pub path: String,
    pub expanded: bool,
}

#[derive(Debug, Default)]
pub struct Stopped {
    thread: i64,
    /// Por que parou, quando não é um ponto de interrupção nem um passo.
    pub reason: Option<SharedString>,
    pub frames: Vec<Frame>,
    pub frame: usize,
    locals: Vec<Variable>,
    children: HashMap<i64, Vec<Variable>>,
    watches: Vec<Variable>,
}

impl Stopped {
    fn location(&self) -> Option<&(PathBuf, u32)> {
        self.frames.get(self.frame)?.source.as_ref()
    }
}

struct Session {
    client: Rc<DapClient>,
    thread: Option<i64>,
    stopped: Option<Stopped>,
    exit_code: Option<i64>,
    _events: Task<()>,
}

pub struct Debugger {
    tool: Netcoredbg,
    breakpoints: Vec<Breakpoint>,
    watches: Vec<String>,
    expanded: HashSet<String>,
    session: Option<Session>,
    /// Muda a cada parada, para descartar respostas sobre a anterior.
    generation: usize,
}

impl EventEmitter<DebuggerEvent> for Debugger {}

impl Debugger {
    pub fn new(dirs: &AppDirs) -> Self {
        Self {
            tool: Netcoredbg::new(&dirs.tools_dir()),
            breakpoints: Vec::new(),
            watches: Vec::new(),
            expanded: HashSet::new(),
            session: None,
            generation: 0,
        }
    }

    pub fn tool(&self) -> &Netcoredbg {
        &self.tool
    }

    pub fn is_active(&self) -> bool {
        self.session.is_some()
    }

    pub fn stopped(&self) -> Option<&Stopped> {
        self.session.as_ref()?.stopped.as_ref()
    }

    pub fn breakpoints(&self) -> &[Breakpoint] {
        &self.breakpoints
    }

    pub fn set_breakpoints(&mut self, breakpoints: Vec<Breakpoint>, cx: &mut Context<Self>) {
        self.breakpoints = breakpoints;
        cx.notify();
    }

    pub fn toggle_breakpoint(&mut self, path: &Path, line: usize, cx: &mut Context<Self>) {
        let before = self.breakpoints.len();
        self.breakpoints.retain(|point| !(point.line == line && point.path == path));
        if self.breakpoints.len() == before {
            self.breakpoints.push(Breakpoint { path: path.to_path_buf(), line, condition: None });
            self.breakpoints.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        }
        self.send_breakpoints(path, cx);
        cx.notify();
    }

    /// Define quando o ponto da linha para o programa, criando-o se preciso.
    pub fn set_condition(
        &mut self,
        path: &Path,
        line: usize,
        condition: String,
        cx: &mut Context<Self>,
    ) {
        let position = |points: &[Breakpoint]| {
            points.iter().position(|point| point.line == line && point.path == path)
        };
        if position(&self.breakpoints).is_none() {
            self.toggle_breakpoint(path, line, cx);
        }
        if let Some(index) = position(&self.breakpoints) {
            self.breakpoints[index].condition = Some(condition).filter(|text| !text.is_empty());
        }
        self.send_breakpoints(path, cx);
        cx.notify();
    }

    pub fn condition(&self, path: &Path, line: usize) -> Option<&str> {
        let mut points = self.breakpoints.iter();
        points.find(|point| point.line == line && point.path == path)?.condition.as_deref()
    }

    fn breakpoint_arguments(&self, path: &Path) -> Value {
        let points = self.breakpoints.iter().filter(|point| point.path == path);
        // O netcoredbg recusa uma condição nula, mas aceita uma vazia.
        let condition = |point: &Breakpoint| point.condition.clone().unwrap_or_default();
        let points: Vec<_> = points
            .map(|point| json!({"line": point.line + 1, "condition": condition(point)}))
            .collect();
        json!({"source": {"path": path}, "breakpoints": points})
    }

    fn send_breakpoints(&self, path: &Path, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            let arguments = self.breakpoint_arguments(path);
            let sending = request(&session.client, "setBreakpoints", arguments);
            cx.spawn(async move |this, cx| {
                if let Err(error) = sending.await {
                    this.update(cx, |_, cx| cx.emit(DebuggerEvent::Log(error.to_string()))).ok();
                }
            })
            .detach();
        }
    }

    /// Passa a mostrar a depuração em um documento e a acompanhar as edições dele.
    ///
    /// Chame depois de ligar o suporte a C#: a dica sobre o código é a dele com o programa solto.
    pub fn attach(&mut self, panel: &Entity<DocumentPanel>, cx: &mut Context<Self>) {
        let path = panel.read(cx).document().path().to_path_buf();
        if path.extension().is_none_or(|extension| extension != "cs") {
            return;
        }
        let debugger = cx.weak_entity();
        let editor = panel.read(cx).editor().clone();
        let mut previous = editor.update(cx, |editor, cx| {
            let marks = Marks { debugger: debugger.clone(), path: path.clone() };
            editor.create_line_decorations_collection(Rc::new(marks), cx);
            let lsp = editor.lsp_mut();
            let inner = lsp.hover_provider.take();
            let values = Rc::new(Values { debugger, path: path.clone(), inner });
            lsp.hover_provider = Some(values.clone());
            lsp.inlay_hint_provider = Some(values);
            editor.text().clone()
        });
        cx.subscribe(&editor, move |this, editor, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let text = editor.read(cx).text().clone();
            if text.lines_len() != previous.lines_len() {
                this.follow_edit(&path, &previous.to_string(), &text.to_string(), cx);
            }
            previous = text;
        })
        .detach();
        // Quem desenha as marcas e os valores é o editor, que precisa saber que algo mudou.
        let debugger = cx.entity();
        editor.update(cx, |_, cx| {
            cx.observe(&debugger, |editor, _, cx| editor.refresh(cx)).detach();
        });
    }

    fn follow_edit(&mut self, path: &Path, old: &str, new: &str, cx: &mut Context<Self>) {
        let mut moved = false;
        for point in self.breakpoints.iter_mut().filter(|point| point.path == path) {
            let line = line_after_edit(old, new, point.line);
            moved |= line != point.line;
            point.line = line;
        }
        if moved {
            self.breakpoints.dedup_by(|next, kept| {
                let same = next.line == kept.line && next.path == kept.path;
                if same && kept.condition.is_none() {
                    kept.condition = next.condition.take();
                }
                same
            });
            cx.notify();
        }
    }

    /// Inicia o programa e envia os pontos de interrupção.
    pub fn start(&mut self, launch: &Launch, cx: &mut Context<Self>) -> Result<(), String> {
        self.begin("launch", launch.to_json(), cx)
    }

    /// Depura um processo que já existe.
    pub fn attach_to(&mut self, process: i64, cx: &mut Context<Self>) -> Result<(), String> {
        self.begin("attach", json!({"processId": process, "justMyCode": true}), cx)
    }

    fn begin(
        &mut self,
        command: &str,
        arguments: Value,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (sender, events) = async_channel::unbounded();
        let client = self.tool.start(move |event| {
            sender.try_send(event).ok();
        });
        let client = Rc::new(client.map_err(|error| error.to_string())?);
        let listening = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this.update(cx, |this, cx| this.on_event(event, cx)).is_err() {
                    return;
                }
            }
        });
        let mut requests = vec![
            request(
                &client,
                "initialize",
                json!({
                    "clientID": "olaria", "adapterID": "coreclr", "pathFormat": "path",
                    "linesStartAt1": true, "columnsStartAt1": true,
                }),
            ),
            request(&client, command, arguments),
        ];
        let paths: HashSet<_> = self.breakpoints.iter().map(|point| &*point.path).collect();
        for path in paths {
            requests.push(request(&client, "setBreakpoints", self.breakpoint_arguments(path)));
        }
        let filters = json!({"filters": ["user-unhandled"]});
        requests.push(request(&client, "setExceptionBreakpoints", filters));
        requests.push(request(&client, "configurationDone", json!({})));
        cx.spawn(async move |this, cx| {
            for request in requests {
                if let Err(error) = request.await {
                    let message = format!("Não foi possível depurar: {error}");
                    this.update(cx, |this, cx| this.end(message.into(), cx)).ok();
                    return;
                }
            }
        })
        .detach();
        self.session = Some(Session {
            client,
            thread: None,
            stopped: None,
            exit_code: None,
            _events: listening,
        });
        cx.notify();
        Ok(())
    }

    /// Encerra o programa depurado.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.end("Interrompido".into(), cx);
    }

    fn end(&mut self, message: SharedString, cx: &mut Context<Self>) {
        if self.session.take().is_some() {
            self.generation += 1;
            cx.emit(DebuggerEvent::Ended(message));
            cx.notify();
        }
    }

    fn on_event(&mut self, event: DapEvent, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else { return };
        let DapEvent::Event { name, body } = event else {
            return self.end("O depurador foi encerrado".into(), cx);
        };
        match name.as_str() {
            "stopped" => {
                let thread = body["threadId"].as_i64().unwrap_or_default();
                session.thread = Some(thread);
                let reason = match body["reason"].as_str() {
                    Some("exception") => body["text"].as_str().map(|text| text.to_owned().into()),
                    _ => None,
                };
                self.load_stack(thread, reason, cx);
            }
            "continued" => {
                session.stopped = None;
                self.generation += 1;
                cx.notify();
            }
            "thread" if session.thread.is_none() => session.thread = body["threadId"].as_i64(),
            "exited" => session.exit_code = body["exitCode"].as_i64(),
            "terminated" => {
                let message = match session.exit_code {
                    Some(code) => format!("Encerrado com código {code}"),
                    None => "Encerrado".to_owned(),
                };
                self.end(message.into(), cx);
            }
            "output" => {
                let text = body["output"].as_str().unwrap_or_default().trim_end();
                if !text.is_empty() {
                    cx.emit(DebuggerEvent::Log(text.to_owned()));
                }
            }
            _ => {}
        }
    }

    fn load_stack(&mut self, thread: i64, reason: Option<SharedString>, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let client = session.client.clone();
        self.generation += 1;
        let generation = self.generation;
        let stack = request(&client, "stackTrace", json!({"threadId": thread, "levels": 200}));
        let exception = reason
            .is_some()
            .then(|| request(&client, "exceptionInfo", json!({"threadId": thread})));
        cx.spawn(async move |this, cx| {
            let frames = match stack.await {
                Ok(body) => parse_frames(&body),
                Err(_) => Vec::new(),
            };
            let detail = match exception {
                Some(exception) => exception.await.ok().and_then(|body| {
                    let details = &body["details"];
                    let name = details["typeName"].as_str()?;
                    let message = details["message"].as_str().unwrap_or_default();
                    Some(SharedString::from(format!("{name}: {message}")))
                }),
                None => None,
            };
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                // O código do usuário interessa mais que o do .NET que ele chamou.
                let frame = frames.iter().position(|frame| frame.source.is_some()).unwrap_or(0);
                if let Some(session) = &mut this.session {
                    let reason = detail.or(reason);
                    session.stopped =
                        Some(Stopped { thread, reason, frames, ..Stopped::default() });
                }
                cx.emit(DebuggerEvent::Stopped);
                this.select_frame(frame, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Mostra o código e as variáveis de outro ponto da pilha.
    pub fn select_frame(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else { return };
        let Some(stopped) = &mut session.stopped else { return };
        stopped.frame = index;
        stopped.locals.clear();
        stopped.children.clear();
        stopped.watches.clear();
        if let Some((path, line)) = stopped.location() {
            cx.emit(DebuggerEvent::ShowCode(path.clone(), (*line, 0)));
        }
        cx.notify();
        let Some(frame) = stopped.frames.get(index).map(|frame| frame.id) else { return };
        let client = session.client.clone();
        let generation = self.generation;
        let scopes = request(&client, "scopes", json!({"frameId": frame}));
        cx.spawn(async move |this, cx| {
            let Ok(scopes) = scopes.await else { return };
            let mut locals = Vec::new();
            for scope in scopes["scopes"].as_array().into_iter().flatten() {
                let reference = scope["variablesReference"].as_i64().unwrap_or_default();
                locals.extend(load_variables(&client, reference).await);
            }
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                if let Some(stopped) = this.stopped_mut().filter(|stopped| stopped.frame == index) {
                    stopped.locals = locals;
                    cx.notify();
                }
                this.evaluate_watches(cx);
                this.load_expanded(cx);
            })
            .ok();
        })
        .detach();
    }

    fn stopped_mut(&mut self) -> Option<&mut Stopped> {
        self.session.as_mut()?.stopped.as_mut()
    }

    /// Variáveis visíveis, com os campos das que estão abertas.
    pub fn locals(&self) -> Vec<VariableRow> {
        self.stopped().map(|stopped| self.rows(stopped, &stopped.locals)).unwrap_or_default()
    }

    pub fn watched(&self) -> Vec<VariableRow> {
        if let Some(stopped) = self.stopped()
            && stopped.watches.len() == self.watches.len()
        {
            return self.rows(stopped, &stopped.watches);
        }
        let unknown = |name: &String| VariableRow {
            variable: Variable {
                name: name.clone(),
                value: String::new(),
                kind: String::new(),
                reference: 0,
            },
            depth: 0,
            path: name.clone(),
            expanded: false,
        };
        self.watches.iter().map(unknown).collect()
    }

    fn rows(&self, stopped: &Stopped, variables: &[Variable]) -> Vec<VariableRow> {
        let mut rows = Vec::new();
        let mut pending: Vec<_> =
            variables.iter().rev().map(|variable| (variable, 0, variable.name.clone())).collect();
        while let Some((variable, depth, path)) = pending.pop() {
            let expanded = variable.reference != 0 && self.expanded.contains(&path);
            if expanded {
                let children = stopped.children.get(&variable.reference).into_iter().flatten();
                pending.extend(
                    children
                        .rev()
                        .map(|child| (child, depth + 1, format!("{path}.{}", child.name))),
                );
            }
            rows.push(VariableRow { variable: variable.clone(), depth, path, expanded });
        }
        rows
    }

    pub fn toggle_variable(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_owned());
        }
        self.load_expanded(cx);
        cx.notify();
    }

    /// Busca os campos das variáveis abertas que ainda não vieram, um nível por vez.
    fn load_expanded(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let Some(stopped) = &session.stopped else { return };
        let mut rows = self.locals();
        rows.extend(self.watched());
        let missing = rows
            .iter()
            .filter(|row| row.expanded)
            .map(|row| row.variable.reference)
            .find(|reference| !stopped.children.contains_key(reference));
        let Some(reference) = missing else { return };
        let (client, generation) = (session.client.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let children = load_variables(&client, reference).await;
            this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                if let Some(stopped) = this.stopped_mut() {
                    stopped.children.insert(reference, children);
                    this.load_expanded(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn add_watch(&mut self, expression: String, cx: &mut Context<Self>) {
        if !expression.is_empty() && !self.watches.contains(&expression) {
            self.watches.push(expression);
            self.evaluate_watches(cx);
            cx.notify();
        }
    }

    pub fn remove_watch(&mut self, expression: &str, cx: &mut Context<Self>) {
        self.watches.retain(|watch| watch != expression);
        if let Some(stopped) = self.stopped_mut() {
            stopped.watches.retain(|watch| watch.name != expression);
        }
        cx.notify();
    }

    fn evaluate_watches(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation;
        let evaluating: Vec<_> = self
            .watches
            .iter()
            .filter_map(|watch| Some((watch.clone(), self.evaluate(watch, "watch")?)))
            .collect();
        cx.spawn(async move |this, cx| {
            let mut watches = Vec::new();
            for (name, evaluation) in evaluating {
                watches.push(match evaluation.await {
                    Ok(variable) => Variable { name, ..variable },
                    Err(error) => {
                        let value = error.to_string();
                        Variable { name, value, kind: String::new(), reference: 0 }
                    }
                });
            }
            this.update(cx, |this, cx| {
                if this.generation == generation
                    && let Some(stopped) = this.stopped_mut()
                {
                    stopped.watches = watches;
                    this.load_expanded(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Calcula uma expressão no ponto escolhido da pilha. `None` com o programa solto.
    fn evaluate(
        &self,
        expression: &str,
        context: &str,
    ) -> Option<impl Future<Output = Result<Variable, RpcError>> + use<>> {
        let session = self.session.as_ref()?;
        let stopped = session.stopped.as_ref()?;
        let frame = stopped.frames.get(stopped.frame)?.id;
        let arguments = json!({"expression": expression, "frameId": frame, "context": context});
        let name = expression.to_owned();
        let evaluating = request(&session.client, "evaluate", arguments);
        Some(async move {
            let body = evaluating.await?;
            let text = |field: &str| body[field].as_str().unwrap_or_default().to_owned();
            Ok(Variable {
                name,
                value: text("result"),
                kind: text("type"),
                reference: body["variablesReference"].as_i64().unwrap_or_default(),
            })
        })
    }

    /// Manda o programa andar: `continue`, `next`, `stepIn` ou `stepOut`.
    pub fn resume(&mut self, command: &'static str, cx: &mut Context<Self>) {
        if let Some(session) = &self.session
            && let Some(stopped) = &session.stopped
        {
            self.send(command, json!({"threadId": stopped.thread}), cx);
        }
    }

    pub fn pause(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session
            && session.stopped.is_none()
        {
            self.send("pause", json!({"threadId": session.thread.unwrap_or_default()}), cx);
        }
    }

    fn send(&self, command: &'static str, arguments: Value, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let sending = request(&session.client, command, arguments);
        cx.spawn(async move |this, cx| {
            if let Err(error) = sending.await {
                this.update(cx, |_, cx| cx.emit(DebuggerEvent::Log(error.to_string()))).ok();
            }
        })
        .detach();
    }
}

fn request(
    client: &DapClient,
    command: &str,
    arguments: Value,
) -> impl Future<Output = Result<Value, RpcError>> + use<> {
    let (sender, receiver) = async_channel::bounded(1);
    client.request(command, arguments, move |result| {
        sender.try_send(result).ok();
    });
    async move { receiver.recv().await.unwrap_or(Err(RpcError::Closed)) }
}

async fn load_variables(client: &DapClient, reference: i64) -> Vec<Variable> {
    let body = request(client, "variables", json!({"variablesReference": reference})).await;
    let Ok(body) = body else { return Vec::new() };
    let parse = |value: &Value| {
        let text = |field: &str| value[field].as_str().unwrap_or_default().to_owned();
        Variable {
            name: text("name"),
            value: text("value"),
            kind: text("type"),
            reference: value["variablesReference"].as_i64().unwrap_or_default(),
        }
    };
    body["variables"].as_array().into_iter().flatten().map(parse).collect()
}

fn parse_frames(body: &Value) -> Vec<Frame> {
    let frames = body["stackFrames"].as_array().into_iter().flatten();
    frames
        .map(|frame| {
            let line = frame["line"].as_u64().and_then(|line| u32::try_from(line).ok());
            let path = frame["source"]["path"].as_str().map(PathBuf::from);
            Frame {
                id: frame["id"].as_i64().unwrap_or_default(),
                name: frame["name"].as_str().unwrap_or_default().to_owned(),
                source: path.zip(line.and_then(|line| line.checked_sub(1))),
            }
        })
        .collect()
}

/// Pontos de interrupção e linha atual na margem do editor.
struct Marks {
    debugger: WeakEntity<Debugger>,
    path: PathBuf,
}

impl LineDecorationProvider for Marks {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let Some(debugger) = self.debugger.upgrade() else { return Vec::new() };
        let debugger = debugger.read(cx);
        let current = debugger
            .stopped()
            .and_then(Stopped::location)
            .filter(|(path, _)| *path == self.path)
            .map(|(_, line)| *line as usize);
        let colors = accents(cx);
        let mut marks: Vec<_> = debugger
            .breakpoints
            .iter()
            .filter(|point| point.path == self.path && rows.contains(&point.line))
            .filter(|point| current != Some(point.line))
            .map(|point| {
                LineDecoration::new(point.line)
                    .with_gutter_icon(AppIcon::Breakpoint.path(), colors.breakpoint)
                    .with_background(colors.breakpoint.opacity(0.10))
            })
            .collect();
        if let Some(line) = current.filter(|line| rows.contains(line)) {
            marks.push(
                LineDecoration::new(line)
                    .with_gutter_icon(AppIcon::CurrentLine.path(), colors.current_line)
                    .with_background(colors.current_line.opacity(0.22)),
            );
        }
        marks
    }

    fn has_gutter_icons(&self) -> bool {
        true
    }
}

/// Valores das variáveis no próprio código, com o programa parado.
struct Values {
    debugger: WeakEntity<Debugger>,
    path: PathBuf,
    inner: Option<Rc<dyn HoverProvider>>,
}

impl InlayHintProvider for Values {
    fn inlay_hints(
        &self,
        text: &Rope,
        _: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<InlayHint>>> {
        let Some(debugger) = self.debugger.upgrade() else { return Task::ready(Ok(Vec::new())) };
        let Some(stopped) = debugger.read(cx).stopped() else { return Task::ready(Ok(Vec::new())) };
        let Some((_, line)) = stopped.location().filter(|(path, _)| *path == self.path) else {
            return Task::ready(Ok(Vec::new()));
        };
        let source = text.to_string();
        let hints = inline_values(&source, *line as usize, &stopped.locals);
        let hints = hints.into_iter().map(|(row, label)| InlayHint {
            position: text.offset_to_position(text.line_end_offset(row)),
            label: InlayHintLabel::String(label),
            kind: None,
            text_edits: None,
            tooltip: None,
            padding_left: Some(true),
            padding_right: None,
            data: None,
        });
        Task::ready(Ok(hints.collect()))
    }
}

/// Em que linha mostrar cada valor: a mais próxima, para cima, que cita a variável.
///
/// shortcut: procura por texto em 60 linhas; saber onde o método começa exigiria a árvore do C#.
fn inline_values(source: &str, current: usize, variables: &[Variable]) -> Vec<(usize, String)> {
    let lines: Vec<_> = source.split('\n').take(current + 1).collect();
    let mut found: Vec<(usize, String)> = Vec::new();
    for variable in variables {
        let mut rows = lines.iter().enumerate().rev().take(60);
        let Some((row, _)) = rows.find(|(_, line)| mentions(line, &variable.name)) else {
            continue;
        };
        let value: String = variable.value.chars().take(60).collect();
        let label = format!("{}: {value}", variable.name);
        match found.iter_mut().find(|(other, _)| *other == row) {
            Some((_, labels)) => *labels = format!("{labels}   {label}"),
            None => found.push((row, label)),
        }
    }
    found
}

/// Se a linha cita o nome como uma palavra inteira, e não como membro de outro objeto.
fn mentions(line: &str, name: &str) -> bool {
    let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
    line.match_indices(name).any(|(start, _)| {
        let before = line[..start].chars().next_back();
        let after = line[start + name.len()..].chars().next();
        !before.is_some_and(|letter| is_word(letter) || letter == '.')
            && !after.is_some_and(is_word)
    })
}

/// Expressão sob o ponteiro, com o caminho à esquerda: em `pedido.Itens`, apontar para `Itens`
/// calcula os dois.
fn expression_at(line: &str, column: usize) -> Option<(Range<usize>, &str)> {
    let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
    let end =
        column + line.get(column..)?.find(|letter| !is_word(letter)).unwrap_or(line.len() - column);
    let start = line[..end]
        .rfind(|letter| !is_word(letter) && letter != '.')
        .map_or(0, |start| start + line[start..].chars().next().map_or(1, char::len_utf8));
    let text = line[start..end].trim_start_matches('.');
    let first = text.chars().next()?;
    (!first.is_numeric()).then_some((end - text.len()..end, text))
}

impl HoverProvider for Values {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Option<Hover>>> {
        let fallback = match &self.inner {
            Some(inner) => inner.hover(text, offset, window, cx),
            None => Task::ready(Ok(None)),
        };
        let source = text.to_string();
        let start = source[..offset].rfind('\n').map_or(0, |end| end + 1);
        let line = source[start..].split('\n').next().unwrap_or_default();
        let Some((range, expression)) = expression_at(line, offset - start) else {
            return fallback;
        };
        let evaluating = self
            .debugger
            .upgrade()
            .and_then(|debugger| debugger.read(cx).evaluate(expression, "hover"));
        let Some(evaluating) = evaluating else { return fallback };
        let expression = expression.to_owned();
        let range = lsp_types::Range::new(
            text.offset_to_position(start + range.start),
            text.offset_to_position(start + range.end),
        );
        cx.spawn(async move |_| {
            let Ok(variable) = evaluating.await else { return fallback.await };
            let value =
                format!("```csharp\n{expression} = {}\n```\n{}", variable.value, variable.kind);
            let contents =
                HoverContents::Markup(MarkupContent { kind: MarkupKind::Markdown, value });
            Ok(Some(Hover { contents, range: Some(range) }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expression_includes_the_path_to_the_member() {
        let line = "    var n = pedido.Itens.Count + 10;";
        let at = |text: &str| line.find(text).unwrap();
        assert_eq!(expression_at(line, at("Itens")).unwrap().1, "pedido.Itens");
        assert_eq!(expression_at(line, at("edido")).unwrap().1, "pedido");
        assert_eq!(expression_at(line, at("10")), None);
        assert_eq!(expression_at(line, at(" +")).unwrap().1, "pedido.Itens.Count");
        assert_eq!(expression_at("", 0), None);
    }

    #[test]
    fn values_go_to_the_closest_mention_above() {
        let variable = |name: &str, value: &str| Variable {
            name: name.into(),
            value: value.into(),
            kind: String::new(),
            reference: 0,
        };
        let source = "int a = 1;\nint b = a;\nx.b = 2;\nfim(a);\na = 3;";
        let variables = [variable("a", "1"), variable("b", "7"), variable("z", "0")];
        let values = inline_values(source, 3, &variables);
        assert_eq!(values, [(3, "a: 1".to_owned()), (1, "b: 7".to_owned())]);
    }
}
