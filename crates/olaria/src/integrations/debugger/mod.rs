//! Debug session: breakpoints, stopped program, variables and stack.

mod client;
mod editor;
mod variables;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    Context, Entity, EventEmitter, SharedString, Task,
    component::input::{InputEvent, RopeExt as _},
};
use olaria_core::{
    config::settings::AppDirs,
    debug::{
        breakpoint::{Breakpoint, line_after_edit},
        dap::{DapClient, DapEvent, Launch, Netcoredbg},
    },
};
use serde_json::{Value, json};

use crate::views::editor::DocumentPanel;
use client::{load_variables, parse_frames, request};
use editor::{Marks, Values};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebuggerEvent {
    /// The program stopped, or another stack frame was selected.
    ShowCode(PathBuf, (u32, u32)),
    /// The program stopped by itself: at a breakpoint, a step or an exception.
    Stopped,
    Log(String),
    Ended(SharedString),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub id: i64,
    pub name: String,
    /// File and line, 0-based. `None` in code without source.
    pub source: Option<(PathBuf, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub kind: String,
    /// Nonzero when there are fields inside.
    pub reference: i64,
}

/// A row of the variables tree, already in display order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableRow {
    pub variable: Variable,
    pub depth: usize,
    /// Path from the root, which stays valid at the next stop.
    pub path: String,
    pub expanded: bool,
}

#[derive(Debug, Default)]
pub struct Stopped {
    thread: i64,
    /// Why it stopped, when it is neither a breakpoint nor a step.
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
    /// Changes on each stop, to discard responses about the previous one.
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

    /// Moves the breakpoints of `from`, or of files inside it, to the same place in `to`.
    pub fn remap_paths(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let mut moved = Vec::new();
        for point in &mut self.breakpoints {
            if let Some(new) = olaria_core::files::remap(&point.path, from, to) {
                moved.push(std::mem::replace(&mut point.path, new.clone()));
                moved.push(new);
            }
        }
        if moved.is_empty() {
            return;
        }
        self.breakpoints.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        moved.sort();
        moved.dedup();
        // The old paths are sent empty, so the program being debugged forgets them.
        for path in &moved {
            self.send_breakpoints(path, cx);
        }
        cx.notify();
    }

    /// Drops the breakpoints of a deleted file, or of the files in a deleted folder.
    pub fn forget_under(&mut self, path: &Path, cx: &mut Context<Self>) {
        let gone: Vec<PathBuf> = self
            .breakpoints
            .iter()
            .filter(|point| point.path.starts_with(path))
            .map(|point| point.path.clone())
            .collect();
        if gone.is_empty() {
            return;
        }
        self.breakpoints.retain(|point| !point.path.starts_with(path));
        for path in gone {
            self.send_breakpoints(&path, cx);
        }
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

    /// Sets when the line's breakpoint stops the program, creating it if needed.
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
        // netcoredbg rejects a null condition, but accepts an empty one.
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

    /// Starts showing debugging in a document and tracking its edits.
    ///
    /// Call after enabling C# support: the code hover is the C# one while the program runs.
    pub fn attach(&mut self, panel: &Entity<DocumentPanel>, cx: &mut Context<Self>) {
        let path = panel.read(cx).document().path().to_path_buf();
        if path.extension().is_none_or(|extension| extension != "cs") {
            return;
        }
        let debugger = cx.weak_entity();
        let editor = panel.read(cx).editor().clone();
        let panel = panel.downgrade();
        let marks_panel = panel.clone();
        let mut previous = editor.update(cx, |editor, cx| {
            let marks = Marks { debugger: debugger.clone(), panel: panel.clone() };
            editor.create_line_decorations_collection(Rc::new(marks), cx);
            let lsp = editor.lsp_mut();
            let inner = lsp.hover_provider.take();
            let hints = lsp.inlay_hint_provider.take();
            let values = Rc::new(Values { debugger, panel: panel.clone(), inner, hints });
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
                let Some(panel) = panel.upgrade() else { return };
                let path = panel.read(cx).document().path().to_path_buf();
                this.follow_edit(&path, &previous.to_string(), &text.to_string(), cx);
            }
            previous = text;
        })
        .detach();
        // The editor draws the markers and values, and it needs to know something changed.
        let debugger = cx.entity();
        editor.update(cx, |_, cx| {
            cx.observe(&debugger, |editor, _, cx| editor.refresh(cx)).detach();
        });
        // The scrollbar marks the lines with a breakpoint.
        if let Some(panel) = marks_panel.upgrade() {
            let lines = |debugger: &Self, path: &Path| -> Vec<usize> {
                let points = debugger.breakpoints.iter().filter(|point| point.path == path);
                points.map(|point| point.line).collect()
            };
            let now = lines(self, &path);
            panel.update(cx, |panel, cx| {
                panel.set_breakpoint_lines(now, cx);
                cx.observe(&debugger, move |panel, debugger, cx| {
                    let path = panel.document().path().to_path_buf();
                    let found = lines(debugger.read(cx), &path);
                    panel.set_breakpoint_lines(found, cx);
                })
                .detach();
            });
        }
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

    /// Starts the program and sends the breakpoints.
    pub fn start(&mut self, launch: &Launch, cx: &mut Context<Self>) -> Result<(), String> {
        self.begin("launch", launch.to_json(), cx)
    }

    /// Debugs a process that already exists.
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

    /// Terminates the debugged program.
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
                // The user's code matters more than the .NET code it called.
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

    /// Shows the code and variables of another stack frame.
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

    /// Makes the program move: `continue`, `next`, `stepIn` or `stepOut`.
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
