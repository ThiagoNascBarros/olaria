//! The life of a debug session: starting, stopping at a place, moving on and ending.

use std::{
    collections::{HashMap, HashSet},
    io,
    rc::Rc,
};

use gpui_kit::{Context, SharedString};
use olaria_core::{
    debug::{
        dap::{DapClient, DapEvent, Launch, Netcoredbg},
        hit_rules::Hits,
        hot_reload::APPLIED,
        modules,
    },
    protocol::rpc::RpcError,
};
use serde_json::{Value, json};

use super::{
    Debugger, DebuggerEvent, Session, SessionId, Stopped,
    breakpoints::Target,
    client::{load_variables, parse_frames, request},
    stops::{Cause, Step},
};

/// Receives the events of a debugger, on a thread of its own.
pub(super) type OnEvent = Box<dyn Fn(DapEvent) + Send>;

impl Debugger {
    /// Starts the program and sends the breakpoints.
    pub fn start(
        &mut self,
        name: impl Into<SharedString>,
        launch: &Launch,
        cx: &mut Context<Self>,
    ) -> Result<SessionId, String> {
        let mut arguments = launch.to_json();
        arguments["justMyCode"] = self.options.just_my_code.into();
        arguments["enableStepFiltering"] = self.options.skip_properties.into();
        self.begin(name.into(), "launch", arguments, Netcoredbg::start, cx)
    }

    /// Starts the program inside a container, with the debugger that `command` reaches there.
    pub fn start_in_container(
        &mut self,
        name: impl Into<SharedString>,
        mut command: std::process::Command,
        mut arguments: Value,
        cx: &mut Context<Self>,
    ) -> Result<SessionId, String> {
        arguments["justMyCode"] = self.options.just_my_code.into();
        arguments["enableStepFiltering"] = self.options.skip_properties.into();
        let start = move |tool: &Netcoredbg, on_event| tool.start_remote(&mut command, on_event);
        self.begin(name.into(), "launch", arguments, start, cx)
    }

    /// Debugs a process that already exists. With `keeps`, it goes on when the session ends.
    pub fn attach_to(
        &mut self,
        name: impl Into<SharedString>,
        process: i64,
        keeps: bool,
        cx: &mut Context<Self>,
    ) -> Result<SessionId, String> {
        let arguments = json!({"processId": process, "justMyCode": self.options.just_my_code,
            "enableStepFiltering": self.options.skip_properties});
        let id = self.begin(name.into(), "attach", arguments, Netcoredbg::start, cx)?;
        if let Some(session) = self.sessions.iter_mut().find(|session| session.id == id) {
            session.process = Some(process);
            if keeps {
                session.client.keep_debuggee();
            }
        }
        Ok(id)
    }

    pub(super) fn begin(
        &mut self,
        name: SharedString,
        command: &str,
        arguments: Value,
        start: impl FnOnce(&Netcoredbg, OnEvent) -> io::Result<DapClient>,
        cx: &mut Context<Self>,
    ) -> Result<SessionId, String> {
        let (sender, events) = async_channel::unbounded();
        let on_event = Box::new(move |event| {
            sender.try_send(event).ok();
        });
        let client = start(&self.tool, on_event);
        let client = Rc::new(client.map_err(|error| error.to_string())?);
        let id = self.number();
        let listening = cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this.update(cx, |this, cx| this.on_event(id, event, cx)).is_err() {
                    return;
                }
            }
        });
        let starting = [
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
        let going = self.next_destination.as_ref();
        let mut targets = self.targets();
        targets.extend(going.map(|going| Target::File(going.path.clone())));
        targets.sort();
        targets.dedup();
        let placing: Vec<_> = targets
            .iter()
            .map(|target| self.place_points(id, &client, going, target, cx))
            .collect();
        let filters = json!({"filters": ["user-unhandled"]});
        let finishing = [
            request(&client, "setExceptionBreakpoints", filters),
            request(&client, "configurationDone", json!({})),
        ];
        cx.spawn(async move |this, cx| {
            let requests = async {
                for request in starting {
                    request.await?;
                }
                for placed in placing {
                    placed.await?;
                }
                for request in finishing {
                    request.await?;
                }
                Ok::<_, RpcError>(())
            };
            if let Err(error) = requests.await {
                {
                    let message = format!("Não foi possível depurar: {error}");
                    this.update(cx, |this, cx| {
                        // Already ended for some other reason: there is nothing to warn about.
                        if this.sessions.iter().any(|session| session.id == id) {
                            cx.emit(DebuggerEvent::Failed(message.clone()));
                            this.end(id, message.into(), cx);
                        }
                    })
                    .ok();
                }
            }
        })
        .detach();
        self.has_several = !self.sessions.is_empty();
        let is_showing = self.stopped().is_some();
        self.sessions.push(Session {
            id,
            name,
            process: None,
            is_hot: false,
            client,
            thread: None,
            stopped: None,
            exit_code: None,
            generation: id,
            seen: HashMap::new(),
            hits: Hits::default(),
            numbers: HashMap::new(),
            lines: HashMap::new(),
            step: None,
            destination: self.next_destination.clone(),
            modules: Vec::new(),
            flagged: HashSet::new(),
            _events: listening,
        });
        if !is_showing {
            self.current = id;
        }
        cx.notify();
        Ok(id)
    }

    /// Ends every session: the programs it started end too.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        for id in self.ids() {
            self.stop_session(id, cx);
        }
    }

    pub fn stop_session(&mut self, id: SessionId, cx: &mut Context<Self>) {
        self.end(id, "Interrompido".into(), cx);
    }

    /// Ends every session and leaves the programs running.
    pub fn detach(&mut self, cx: &mut Context<Self>) {
        for id in self.ids() {
            let Some(session) = self.sessions.iter().find(|session| session.id == id) else {
                continue;
            };
            session.client.keep_debuggee();
            let process = session.process;
            self.leave(id, "Desanexado".into(), process, cx);
        }
    }

    fn ids(&self) -> Vec<SessionId> {
        self.sessions.iter().map(|session| session.id).collect()
    }

    fn end(&mut self, id: SessionId, message: SharedString, cx: &mut Context<Self>) {
        self.leave(id, message, None, cx);
    }

    fn leave(
        &mut self,
        id: SessionId,
        message: SharedString,
        process: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.sessions.iter().position(|session| session.id == id) else { return };
        self.sessions.remove(at);
        cx.emit(DebuggerEvent::Ended(id, message, process));
        if self.current == id {
            self.tip = None;
            let next = self.next_stopped().or(self.sessions.first().map(|session| session.id));
            if let Some(next) = next {
                self.choose_session(next, cx);
            }
        }
        cx.notify();
    }

    /// A program that waits at some place, other than the current one.
    fn next_stopped(&self) -> Option<SessionId> {
        let mut waiting = self.sessions.iter().filter(|session| session.id != self.current);
        waiting.find(|session| session.is_stopped()).map(|session| session.id)
    }

    /// Shows another program in the panels and in the code.
    pub fn choose_session(&mut self, id: SessionId, cx: &mut Context<Self>) {
        self.remember();
        self.current = id;
        self.tip = None;
        if let Some(frame) = self.stopped().map(|stopped| stopped.frame) {
            self.select_frame(frame, cx);
        }
        cx.notify();
    }

    /// Lines of the debugger, with the name of the program when there are several.
    pub(super) fn log(&self, id: SessionId, text: &str, cx: &mut Context<Self>) {
        let session = self.sessions.iter().find(|session| session.id == id);
        let text = match session.filter(|_| self.has_several) {
            Some(session) => {
                let lines = text.lines().map(|line| format!("[{}] {line}", session.name));
                lines.collect::<Vec<_>>().join("\n")
            }
            None => text.to_owned(),
        };
        cx.emit(DebuggerEvent::Log(text));
    }

    fn on_event(&mut self, id: SessionId, event: DapEvent, cx: &mut Context<Self>) {
        let number = self.number();
        let is_current = self.current == id;
        let DapEvent::Event { name, body } = event else {
            return self.end(id, "O depurador foi encerrado".into(), cx);
        };
        if is_current && name == "continued" {
            self.remember();
            self.tip = None;
        }
        let Some(session) = self.sessions.iter_mut().find(|session| session.id == id) else {
            return;
        };
        match name.as_str() {
            "process" => session.process = body["systemProcessId"].as_i64().or(session.process),
            "stopped" => {
                let thread = body["threadId"].as_i64().unwrap_or_default();
                session.thread = Some(thread);
                let reason = match body["reason"].as_str() {
                    Some("exception") => body["text"].as_str().map(|text| text.to_owned().into()),
                    _ => None,
                };
                let cause = match (body["reason"].as_str(), reason) {
                    (Some("breakpoint"), _) => Cause::Breakpoint,
                    (Some("step"), _) => Cause::Step,
                    (_, reason) => Cause::Other(reason),
                };
                self.load_stack(id, thread, cause, cx);
            }
            "continued" => {
                session.stopped = None;
                session.generation = number;
                cx.notify();
            }
            "breakpoint" => {
                session.bind(&body["breakpoint"]);
                cx.notify();
            }
            "module" => {
                modules::apply(&mut session.modules, &body);
                cx.notify();
            }
            APPLIED => self.on_change(id, &body, cx),
            "thread" if session.thread.is_none() => session.thread = body["threadId"].as_i64(),
            "exited" => session.exit_code = body["exitCode"].as_i64(),
            "terminated" => {
                let message = match session.exit_code {
                    Some(code) => format!("Encerrado com código {code}"),
                    None => "Encerrado".to_owned(),
                };
                self.log(id, &message, cx);
                self.end(id, message.into(), cx);
            }
            "output" => {
                let text = body["output"].as_str().unwrap_or_default().trim_end();
                if !text.is_empty() {
                    self.log(id, text, cx);
                }
            }
            _ => {}
        }
    }

    fn load_stack(&mut self, id: SessionId, thread: i64, cause: Cause, cx: &mut Context<Self>) {
        if self.current == id {
            self.remember();
            self.tip = None;
        }
        let generation = self.number();
        let Some(session) = self.sessions.iter_mut().find(|session| session.id == id) else {
            return;
        };
        session.generation = generation;
        let client = session.client.clone();
        let stack = request(&client, "stackTrace", json!({"threadId": thread, "levels": 200}));
        let reason = match &cause {
            Cause::Other(reason) => reason.clone(),
            _ => None,
        };
        let exception = reason
            .is_some()
            .then(|| request(&client, "exceptionInfo", json!({"threadId": thread})));
        cx.spawn(async move |this, cx| {
            let frames = match stack.await {
                Ok(body) => parse_frames(&body),
                Err(_) => Vec::new(),
            };
            if Self::passes_by(&this, id, thread, &cause, &frames, cx).await {
                return;
            }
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
                // The user may be looking at another program that is also waiting.
                let is_busy = this.current != id && this.stopped().is_some();
                let Some(session) = this
                    .sessions
                    .iter_mut()
                    .find(|session| session.id == id && session.generation == generation)
                else {
                    return;
                };
                // The user's code matters more than the .NET code it called.
                let frame = frames.iter().position(|frame| frame.source.is_some()).unwrap_or(0);
                let reason = detail.or(reason);
                session.stopped = Some(Stopped {
                    stop: generation,
                    thread,
                    reason,
                    frames,
                    frame,
                    ..Stopped::default()
                });
                if !is_busy {
                    this.current = id;
                    cx.emit(DebuggerEvent::Stopped);
                    this.select_frame(frame, cx);
                }
                this.load_threads(id, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Shows the code and variables of another stack frame.
    pub fn select_frame(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(session) = self.session_mut() else { return };
        let Some(stopped) = &mut session.stopped else { return };
        stopped.frame = index;
        stopped.autos.clear();
        stopped.locals.clear();
        stopped.children.clear();
        stopped.watches.clear();
        if let Some((path, line)) = stopped.location() {
            cx.emit(DebuggerEvent::ShowCode(path.clone(), (*line, 0)));
        }
        self.tip = None;
        self.load_calls(cx);
        self.load_values(cx);
        cx.notify();
    }

    /// Reads everything about the selected frame, keeping what is shown until it arrives.
    pub(super) fn load_values(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session() else { return };
        let Some(stopped) = &session.stopped else { return };
        let index = stopped.frame;
        let Some(frame) = stopped.frames.get(index).map(|frame| frame.id) else { return };
        let client = session.client.clone();
        let generation = self.generation();
        let scopes = request(&client, "scopes", json!({"frameId": frame}));
        cx.spawn(async move |this, cx| {
            let Ok(scopes) = scopes.await else { return };
            let mut locals = Vec::new();
            for scope in scopes["scopes"].as_array().into_iter().flatten() {
                let reference = scope["variablesReference"].as_i64().unwrap_or_default();
                locals.extend(load_variables(&client, reference).await);
            }
            this.update(cx, |this, cx| {
                if this.generation() != generation {
                    return;
                }
                if let Some(stopped) = this.stopped_mut().filter(|stopped| stopped.frame == index) {
                    stopped.locals = locals;
                    cx.notify();
                }
                this.evaluate_watches(cx);
                this.evaluate_pins(cx);
                this.evaluate_autos(cx);
                this.load_expanded(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn stopped_mut(&mut self) -> Option<&mut Stopped> {
        self.session_mut()?.stopped.as_mut()
    }

    /// Makes the program move: `continue`, `next`, `stepIn` or `stepOut`.
    ///
    /// Continuing goes to the next program that waits, if there is one.
    pub fn resume(&mut self, command: &'static str, cx: &mut Context<Self>) {
        let Some(session) = self.session() else { return };
        let Some(stopped) = &session.stopped else { return };
        let (thread, depth) = (stopped.thread, stopped.frames.len());
        let sending = request(&session.client, command, json!({"threadId": thread}));
        Self::report(sending, cx);
        if let Some(session) = self.session_mut() {
            session.step = Step::new(command, thread, depth);
        }
        if command == "continue"
            && let Some(next) = self.next_stopped()
        {
            self.choose_session(next, cx);
        }
    }

    /// "Interromper tudo": stops every program where it is.
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        for session in self.sessions.iter().filter(|session| !session.is_stopped()) {
            let arguments = json!({"threadId": session.thread.unwrap_or_default()});
            Self::report(request(&session.client, "pause", arguments), cx);
        }
    }

    /// Shows the error of a request that has nothing else to say.
    pub(super) fn report(
        sending: impl Future<Output = Result<Value, RpcError>> + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            if let Err(error) = sending.await {
                this.update(cx, |_, cx| cx.emit(DebuggerEvent::Log(error.to_string()))).ok();
            }
        })
        .detach();
    }
}
