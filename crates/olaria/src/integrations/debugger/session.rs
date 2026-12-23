//! The life of a debug session: starting, stopping at a place, moving on and ending.

use std::{collections::HashSet, rc::Rc};

use gpui_kit::{Context, SharedString};
use olaria_core::debug::dap::{DapEvent, Launch};
use serde_json::{Value, json};

use super::{
    Debugger, DebuggerEvent, Session, Stopped,
    client::{load_variables, parse_frames, request},
};

impl Debugger {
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
        self.seen.clear();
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
            self.tip = None;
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
                self.remember();
                self.tip = None;
                let Some(session) = &mut self.session else { return };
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
        self.remember();
        self.tip = None;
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
        stopped.autos.clear();
        stopped.locals.clear();
        stopped.children.clear();
        stopped.watches.clear();
        if let Some((path, line)) = stopped.location() {
            cx.emit(DebuggerEvent::ShowCode(path.clone(), (*line, 0)));
        }
        self.tip = None;
        self.load_values(cx);
        cx.notify();
    }

    /// Reads everything about the selected frame, keeping what is shown until it arrives.
    pub(super) fn load_values(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let Some(stopped) = &session.stopped else { return };
        let index = stopped.frame;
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
                this.evaluate_pins(cx);
                this.evaluate_autos(cx);
                this.load_expanded(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn stopped_mut(&mut self) -> Option<&mut Stopped> {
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
