//! Answers the requests of the debug adapter protocol with the MI commands of `netcoredbg`.

use std::{
    collections::HashMap,
    io::{BufRead, Write},
    process::ChildStdin,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{
    APPLIED, APPLY, App, HOLD, Sources,
    agent::{self, Greeting, Update},
    mi::{self, Line, quote},
};

/// How long the debugger has before the program goes on: it has to be waiting for it by then.
const HEAD_START: Duration = Duration::from_millis(300);
const ANSWER_TIME: Duration = Duration::from_secs(60);
/// `netcoredbg` applied the change, but this build of it does not tell the program.
const NOT_TOLD: &str = "0x80004001";

pub type Emit = Arc<dyn Fn(Value) + Send + Sync>;

type Answer = Result<Value, String>;

/// What the thread that reads the debugger shares with the one that answers.
#[derive(Default)]
struct Shared {
    answers: HashMap<u64, mpsc::Sender<Answer>>,
    /// The path of each module, by its identifier.
    modules: HashMap<String, String>,
    exception: Value,
    is_running: bool,
    /// Who waits for the program to stop, to change it.
    pausing: Option<mpsc::Sender<bool>>,
    /// The program goes on after a pause nobody asked for.
    is_quiet: bool,
}

/// Turns the lines of the debugger into events.
pub struct Events {
    shared: Arc<Mutex<Shared>>,
    emit: Emit,
}

impl Events {
    /// Reads until the debugger ends.
    pub fn read(&self, output: impl BufRead) {
        for line in output.split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line);
            if let Some(line) = mi::parse(line.trim_end()) {
                self.receive(line);
            }
        }
        // Whoever waits for an answer gives up.
        lock(&self.shared).answers.clear();
    }

    fn receive(&self, line: Line) {
        let (name, values) = match line {
            Line::Answer { number, state, values } => {
                let mut shared = lock(&self.shared);
                let answer = shared.answers.remove(&number);
                let goes_on = state == "running";
                let is_quiet = goes_on && std::mem::take(&mut shared.is_quiet);
                shared.is_running |= goes_on;
                drop(shared);
                if goes_on && !is_quiet {
                    self.event("continued", json!({"allThreadsContinued": true}));
                }
                let result = match state.as_str() {
                    "error" => Err(text(&values["msg"]).to_owned()),
                    _ => Ok(values),
                };
                if let Some(answer) = answer {
                    answer.send(result).ok();
                }
                return;
            }
            Line::Event { name, values } => (name, values),
        };
        match name.as_str() {
            "stopped" => self.stopped(&values),
            "library-loaded" | "library-unloaded" => {
                let id = text(&values["id"]).trim_matches(['{', '}']).to_lowercase();
                let path = text(&values["target-name"]);
                let is_loaded = name == "library-loaded";
                if is_loaded {
                    lock(&self.shared).modules.insert(id.clone(), path.to_owned());
                }
                let name = path.rsplit('/').next().unwrap_or(path);
                let symbols = match text(&values["symbols-loaded"]) {
                    "1" => "Symbols loaded.",
                    _ => "Symbols not found.",
                };
                let module = json!({"id": id, "name": name, "path": path, "symbolStatus": symbols});
                let reason = if is_loaded { "new" } else { "removed" };
                self.event("module", json!({"reason": reason, "module": module}));
            }
            "thread-created" | "thread-exited" => {
                let reason = if name == "thread-created" { "started" } else { "exited" };
                self.event("thread", json!({"reason": reason, "threadId": number(&values["id"])}));
            }
            "breakpoint-modified" => self.event(
                "breakpoint",
                json!({"reason": "changed", "breakpoint": breakpoint(&values["bkpt"])}),
            ),
            "message" => self.event("output", json!({"output": values["text"]})),
            _ => {}
        }
    }

    fn stopped(&self, values: &Value) {
        let reason = match text(&values["reason"]) {
            "exited" => {
                let code = number(&values["exit-code"]);
                self.event("exited", json!({"exitCode": code}));
                return self.event("terminated", json!({}));
            }
            "breakpoint-hit" => "breakpoint",
            "end-stepping-range" => "step",
            "exception-received" => "exception",
            "entry-point-hit" => "entry",
            _ => "pause",
        };
        let mut shared = lock(&self.shared);
        shared.is_running = false;
        shared.exception = values.clone();
        let pausing = shared.pausing.take();
        drop(shared);
        if let Some(pausing) = pausing {
            pausing.send(reason == "pause").ok();
            if reason == "pause" {
                return;
            }
        }
        let thread = number(&values["thread-id"]);
        let body = json!({
            "reason": reason, "threadId": thread, "allThreadsStopped": true,
            "text": values["exception"],
        });
        self.event("stopped", body);
    }

    fn event(&self, name: &str, body: Value) {
        (self.emit)(json!({"type": "event", "event": name, "body": body}));
    }
}

/// A value with something inside, by the number the interface asks for it.
enum Reference {
    Locals {
        thread: i64,
        level: i64,
    },
    /// The name of the value in the debugger and the expression that gives it.
    Members {
        name: String,
        expression: String,
    },
}

/// Answers the requests, one at a time.
pub struct Adapter {
    input: ChildStdin,
    shared: Arc<Mutex<Shared>>,
    emit: Emit,
    app: Option<App>,
    process: i64,
    pipe: String,
    greeting: Greeting,
    sources: Sources,
    updates: (mpsc::Sender<Change>, mpsc::Receiver<Change>),
    /// Whether the changes wait for the user to ask for them.
    holds: bool,
    /// The changes that wait, and whether the user asked for one that is still being compiled.
    held: Vec<Update>,
    expects: bool,
    /// Changes to modules that were not loaded yet.
    waiting: Vec<Update>,
    folder: Option<tempfile::TempDir>,
    commands: u64,
    names: u64,
    frames: Vec<(i64, i64)>,
    references: Vec<Reference>,
    /// The numbers of the breakpoints of each file, and of the functions in "".
    points: HashMap<String, Vec<i64>>,
}

/// A change to apply and where to say how it went.
struct Change(Vec<Update>, mpsc::Sender<Result<(), String>>);

impl Adapter {
    pub fn new(input: ChildStdin, app: App, sources: Sources, emit: Emit) -> (Self, Events) {
        let shared = Arc::<Mutex<Shared>>::default();
        let events = Events { shared: shared.clone(), emit: emit.clone() };
        let adapter = Self {
            input,
            shared,
            emit,
            process: app.process,
            pipe: app.pipe.clone(),
            greeting: app.greeting,
            app: Some(app),
            sources,
            updates: mpsc::channel(),
            holds: false,
            held: Vec::new(),
            expects: false,
            waiting: Vec::new(),
            folder: None,
            commands: 0,
            names: 0,
            frames: Vec::new(),
            references: Vec::new(),
            points: HashMap::new(),
        };
        (adapter, events)
    }

    /// Answers until there is nobody asking.
    pub fn run(mut self, requests: &mpsc::Receiver<Value>) {
        loop {
            match requests.recv_timeout(Duration::from_millis(50)) {
                Ok(request) => self.answer(&request),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            while let Ok(Change(updates, done)) = self.updates.1.try_recv() {
                self.held.extend(updates);
                let applies = !self.holds || std::mem::take(&mut self.expects);
                let result = if applies { self.change_held() } else { Ok(()) };
                done.send(result).ok();
            }
            self.change_loaded();
        }
    }

    fn answer(&mut self, request: &Value) {
        let command = text(&request["command"]);
        let answer = self.request(command, &request["arguments"]);
        let mut message = json!({
            "type": "response", "request_seq": request["seq"], "command": command,
            "success": answer.is_ok(),
        });
        match answer {
            Ok(body) => message["body"] = body,
            Err(error) => message["message"] = error.into(),
        }
        (self.emit)(message);
    }

    fn command(&mut self, command: &str) -> Answer {
        self.commands += 1;
        let (sender, answer) = mpsc::channel();
        lock(&self.shared).answers.insert(self.commands, sender);
        writeln!(self.input, "{}-{command}", self.commands).map_err(|error| error.to_string())?;
        answer
            .recv_timeout(ANSWER_TIME)
            .unwrap_or_else(|_| Err("O depurador não respondeu.".to_owned()))
    }

    fn request(&mut self, command: &str, arguments: &Value) -> Answer {
        let thread = number(&arguments["threadId"]);
        match command {
            "attach" => {
                for (option, name) in [
                    ("justMyCode", "just-my-code"),
                    ("enableStepFiltering", "enable-step-filtering"),
                ] {
                    let value = u8::from(arguments[option].as_bool().unwrap_or(true));
                    self.command(&format!("gdb-set {name} {value}"))?;
                }
                Ok(Value::Null)
            }
            "setBreakpoints" => {
                let path = text(&arguments["source"]["path"]).to_owned();
                let place = |point: &Value| quote(&format!("{path}:{}", number(&point["line"])));
                self.place(&path, &arguments["breakpoints"], place)
            }
            "setFunctionBreakpoints" => {
                self.place("", &arguments["breakpoints"], |point| quote(text(&point["name"])))
            }
            "setExceptionBreakpoints" => {
                for filter in arguments["filters"].as_array().into_iter().flatten() {
                    let stage = if filter == "all" { "throw" } else { "user-unhandled" };
                    self.command(&format!("break-exception-insert {stage} *"))?;
                }
                Ok(Value::Null)
            }
            "configurationDone" => self.attach(),
            HOLD => {
                self.holds = arguments["hold"].as_bool().unwrap_or_default();
                self.change_held()?;
                Ok(Value::Null)
            }
            APPLY => {
                self.expects = self.held.is_empty();
                self.change_held()?;
                Ok(Value::Null)
            }
            "continue" => self.go("exec-continue"),
            "next" => self.go(&format!("exec-next --thread {thread}")),
            "stepIn" => self.go(&format!("exec-step --thread {thread}")),
            "stepOut" => self.go(&format!("exec-finish --thread {thread}")),
            "pause" => self.command("exec-interrupt"),
            "disconnect" => self.command("target-detach"),
            "threads" => {
                let threads = self.command("thread-info")?;
                let threads = threads["threads"].as_array().into_iter().flatten();
                let thread = |it: &Value| json!({"id": number(&it["id"]), "name": it["name"]});
                Ok(json!({"threads": threads.map(thread).collect::<Vec<_>>()}))
            }
            "stackTrace" => self.stack(thread),
            "scopes" => {
                let (thread, level) = self.frame(arguments);
                self.references.push(Reference::Locals { thread, level });
                let scope = json!({"name": "Locals", "variablesReference": self.references.len()});
                Ok(json!({"scopes": [scope]}))
            }
            "variables" => self.variables(arguments),
            "evaluate" => {
                let expression = text(&arguments["expression"]).to_owned();
                let place = self.frame(arguments);
                let value = self.create(&expression, place)?;
                let mut value = self.value(&value, &expression);
                value["result"] = value["value"].take();
                Ok(value)
            }
            "setExpression" => {
                let place = self.frame(arguments);
                let value = self.create(text(&arguments["expression"]), place)?;
                // The debugger takes one pair of quotes away.
                let new = text(&arguments["value"]).replace(['\r', '\n'], " ");
                let new = if new.starts_with('"') { format!("\"{new}\"") } else { new };
                let set = self.command(&format!("var-assign {} {new}", text(&value["name"])))?;
                Ok(json!({"value": set["value"]}))
            }
            "exceptionInfo" => {
                let exception = lock(&self.shared).exception.clone();
                let details = json!({
                    "typeName": exception["exception-name"], "message": exception["exception"],
                });
                Ok(json!({"exceptionId": exception["exception-name"], "details": details}))
            }
            _ => Ok(Value::Null),
        }
    }

    /// Attaches to the program while it starts, and only then lets it go on.
    fn attach(&mut self) -> Answer {
        let Some(app) = self.app.take() else { return Ok(Value::Null) };
        app.take_pipe().map_err(|error| error.to_string())?;
        self.receive_changes();
        let process = json!({"systemProcessId": app.process});
        (self.emit)(json!({"type": "event", "event": "process", "body": process}));
        let going = thread::spawn(move || {
            thread::sleep(HEAD_START);
            app.resume()
        });
        lock(&self.shared).is_running = true;
        let attached = self.command(&format!("target-attach {}", self.process));
        if let Ok(Err(error)) = going.join() {
            return Err(error.to_string());
        }
        attached
    }

    /// Takes the changes from `dotnet watch` on a thread of its own.
    fn receive_changes(&self) {
        let (pipe, sender) = (self.pipe.clone(), self.updates.0.clone());
        let greeting = self.greeting.message(self.process);
        let emit = self.emit.clone();
        thread::spawn(move || {
            let served = agent::connect(&pipe).and_then(|mut stream| {
                agent::serve(&mut stream, &greeting, |updates| {
                    let (done, result) = mpsc::channel();
                    sender.send(Change(updates, done)).ok();
                    result.recv().unwrap_or_else(|_| Err("O programa terminou.".into()))
                })
            });
            // When the program ends, the pipe breaks.
            if let Err(error) = served.filter_ended() {
                (emit)(applied(Err(error.to_string()), &[], 0));
            }
        });
    }

    /// The program moves: what was asked about where it was stopped is not valid anymore.
    fn go(&mut self, command: &str) -> Answer {
        self.frames.clear();
        self.references.clear();
        self.command(command)
    }

    fn place(&mut self, key: &str, points: &Value, place: impl Fn(&Value) -> String) -> Answer {
        let old = self.points.remove(key).unwrap_or_default();
        if !old.is_empty() {
            let old: Vec<_> = old.iter().map(i64::to_string).collect();
            self.command(&format!("break-delete {}", old.join(" ")))?;
        }
        let mut placed = Vec::new();
        for point in points.as_array().into_iter().flatten() {
            let condition = match text(&point["condition"]) {
                "" => String::new(),
                condition => format!("-c {} ", quote(condition)),
            };
            placed.push(
                match self.command(&format!("break-insert -f {condition}{}", place(point))) {
                    Ok(answer) => breakpoint(&answer["bkpt"]),
                    Err(error) => json!({"verified": false, "message": error}),
                },
            );
        }
        let numbers = placed.iter().filter_map(|point| point["id"].as_i64()).collect();
        self.points.insert(key.to_owned(), numbers);
        Ok(json!({"breakpoints": placed}))
    }

    fn stack(&mut self, thread: i64) -> Answer {
        // Without this option, a call that was changed since it started has no place.
        let stack = self.command(&format!("stack-list-frames --hot-reload --thread {thread}"))?;
        let mut frames = Vec::new();
        for frame in stack["stack"].as_array().into_iter().flatten() {
            self.frames.push((thread, number(&frame["level"])));
            let mut shown = json!({
                "id": self.frames.len(), "name": frame["func"], "line": number(&frame["line"]),
            });
            if let Some(path) = frame["fullname"].as_str().filter(|path| !path.is_empty()) {
                shown["source"] = json!({"path": path});
            }
            frames.push(shown);
        }
        Ok(json!({"stackFrames": frames}))
    }

    /// Thread and level of the frame of a request.
    fn frame(&self, arguments: &Value) -> (i64, i64) {
        let index = usize::try_from(number(&arguments["frameId"])).ok();
        let frame = index.and_then(|index| self.frames.get(index.checked_sub(1)?));
        frame.or(self.frames.first()).copied().unwrap_or_default()
    }

    fn create(&mut self, expression: &str, (thread, level): (i64, i64)) -> Answer {
        self.names += 1;
        let name = self.names;
        self.command(&format!(
            "var-create olaria{name} {} --thread {thread} --frame {level}",
            quote(expression)
        ))
    }

    /// A value of the debugger as the interface reads it.
    fn value(&mut self, value: &Value, expression: &str) -> Value {
        let has_members = number(&value["numchild"]) > 0;
        if has_members {
            self.references.push(Reference::Members {
                name: text(&value["name"]).to_owned(),
                expression: expression.to_owned(),
            });
        }
        let reference = if has_members { self.references.len() } else { 0 };
        json!({
            "name": value["exp"], "value": value["value"], "type": value["type"],
            "evaluateName": expression, "variablesReference": reference,
        })
    }

    fn variables(&mut self, arguments: &Value) -> Answer {
        let index = usize::try_from(number(&arguments["variablesReference"])).ok();
        let reference = index.and_then(|index| self.references.get(index.checked_sub(1)?));
        let mut found = Vec::new();
        match reference {
            None => return Err("O valor não existe mais.".into()),
            Some(Reference::Locals { thread, level }) => {
                let place = (*thread, *level);
                let list = self.command(&format!(
                    "stack-list-variables --thread {} --frame {}",
                    place.0, place.1
                ))?;
                for variable in list["variables"].as_array().into_iter().flatten() {
                    let name = text(&variable["name"]).to_owned();
                    found.push(match self.create(&name, place) {
                        Ok(value) => self.value(&value, &name),
                        Err(_) => json!({"name": name, "value": variable["value"], "type": ""}),
                    });
                }
            }
            Some(Reference::Members { name, expression }) => {
                let (name, parent) = (name.clone(), expression.clone());
                let range = match arguments["count"].as_i64() {
                    Some(count) => {
                        let start = number(&arguments["start"]);
                        format!(" {start} {}", start + count)
                    }
                    None => String::new(),
                };
                let list =
                    self.command(&format!("var-list-children --simple-values {name}{range}"))?;
                for child in list["children"].as_array().into_iter().flatten() {
                    let member = text(&child["exp"]);
                    let expression = match member.starts_with('[') {
                        true => format!("{parent}{member}"),
                        false => format!("{parent}.{member}"),
                    };
                    found.push(self.value(child, &expression));
                }
            }
        }
        Ok(json!({"variables": found}))
    }

    fn change_held(&mut self) -> Result<(), String> {
        match std::mem::take(&mut self.held) {
            held if held.is_empty() => Ok(()),
            held => self.change(held),
        }
    }

    /// Applies a change, stopping the program for a moment if it is running.
    fn change(&mut self, updates: Vec<Update>) -> Result<(), String> {
        let started = Instant::now();
        let (moves, files) = self.sources.advance();
        let was_running = self.pause();
        let mut result = was_running.clone().map(|_| ());
        if result.is_ok() {
            // Only the first change of each module moves the lines: they are from all of them.
            let mut moved = Vec::new();
            let still = 0_u32.to_le_bytes();
            result = updates.into_iter().try_for_each(|update| {
                let is_first = !moved.contains(&update.module);
                moved.push(update.module.clone());
                self.apply(update, if is_first { &moves } else { &still })
            });
        }
        if was_running == Ok(true) {
            lock(&self.shared).is_quiet = true;
            self.command("exec-continue").ok();
        }
        (self.emit)(applied(result.clone(), &files, started.elapsed().as_millis()));
        result
    }

    /// Stops the program if it is running. Returns whether it has to go on afterwards.
    fn pause(&mut self) -> Result<bool, String> {
        let (sender, stopped) = mpsc::channel();
        let mut shared = lock(&self.shared);
        if !shared.is_running {
            return Ok(false);
        }
        shared.pausing = Some(sender);
        drop(shared);
        self.command("exec-interrupt")?;
        // `false`: it stopped at a breakpoint at the same moment.
        stopped.recv_timeout(ANSWER_TIME).map_err(|_| "O programa não parou.".to_owned())
    }

    fn apply(&mut self, update: Update, moves: &[u8]) -> Result<(), String> {
        let Some(path) = lock(&self.shared).modules.get(&update.module).cloned() else {
            self.waiting.push(update);
            return Ok(());
        };
        if self.folder.is_none() {
            self.folder = Some(tempfile::tempdir().map_err(|error| error.to_string())?);
        }
        let folder = self.folder.as_ref().map(tempfile::TempDir::path).unwrap_or(".".as_ref());
        let mut arguments = quote(path.rsplit('/').next().unwrap_or(&path));
        let pieces = [
            ("metadados", update.metadata.as_slice()),
            ("il", &update.il),
            ("simbolos", &update.symbols),
            ("linhas", moves),
        ];
        for (name, bytes) in pieces {
            let file = folder.join(name);
            std::fs::write(&file, bytes).map_err(|error| error.to_string())?;
            arguments.push(' ');
            arguments.push_str(&quote(&file.to_string_lossy()));
        }
        match self.command(&format!("apply-deltas {arguments}")) {
            Err(error) if !error.contains(NOT_TOLD) => Err(error),
            _ => Ok(()),
        }
    }

    /// Applies the changes to modules that were loaded since then.
    fn change_loaded(&mut self) {
        let shared = lock(&self.shared);
        let is_loaded = |update: &Update| shared.modules.contains_key(&update.module);
        let (ready, waiting) = std::mem::take(&mut self.waiting).into_iter().partition(is_loaded);
        drop(shared);
        self.waiting = waiting;
        let ready: Vec<_> = ready;
        if !ready.is_empty() {
            self.change(ready).ok();
        }
    }
}

trait FilterEnded {
    /// Leaves out the errors of a pipe whose other side is gone.
    fn filter_ended(self) -> Self;
}

impl FilterEnded for std::io::Result<()> {
    fn filter_ended(self) -> Self {
        use std::io::ErrorKind::{BrokenPipe, ConnectionReset, UnexpectedEof};
        self.or_else(|error| match error.kind() {
            BrokenPipe | ConnectionReset | UnexpectedEof => Ok(()),
            _ => Err(error),
        })
    }
}

fn applied(result: Result<(), String>, files: &[String], milliseconds: u128) -> Value {
    let milliseconds = u64::try_from(milliseconds).unwrap_or_default();
    let body = json!({"error": result.err(), "files": files, "milliseconds": milliseconds});
    json!({"type": "event", "event": APPLIED, "body": body})
}

fn breakpoint(point: &Value) -> Value {
    let is_bound = point["warning"].is_null();
    let mut shown = json!({"id": number(&point["number"]), "verified": is_bound});
    if is_bound {
        shown["line"] = number(&point["line"]).into();
    }
    shown
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// A number, which MI writes as text.
fn number(value: &Value) -> i64 {
    value.as_i64().or_else(|| value.as_str()?.parse().ok()).unwrap_or_default()
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(lines: &str) -> Vec<Value> {
        let seen = Arc::<Mutex<Vec<Value>>>::default();
        let sink = seen.clone();
        let emit: Emit = Arc::new(move |event| sink.lock().unwrap().push(event));
        Events { shared: Arc::default(), emit }.read(lines.as_bytes());
        let seen = seen.lock().unwrap();
        seen.iter().map(|event| json!([event["event"], event["body"]])).collect()
    }

    #[test]
    fn lines_become_events() {
        let lines = r#"(gdb)
=library-loaded,id="{AB-1}",target-name="/loja/Loja.dll",symbols-loaded="1"
=breakpoint-modified,bkpt={number="3",line="12"}
=breakpoint-modified,bkpt={number="4",warning="No executable code"}
7^running
*stopped,reason="exception-received",exception-name="System.Exception",exception="não deu",thread-id="9"
*stopped,reason="exited",exit-code="3"
"#;
        assert_eq!(
            events(lines),
            [
                json!(["module", {"reason": "new", "module": {"id": "ab-1", "name": "Loja.dll", "path": "/loja/Loja.dll", "symbolStatus": "Symbols loaded."}}]),
                json!(["breakpoint", {"reason": "changed", "breakpoint": {"id": 3, "verified": true, "line": 12}}]),
                json!(["breakpoint", {"reason": "changed", "breakpoint": {"id": 4, "verified": false}}]),
                json!(["continued", {"allThreadsContinued": true}]),
                json!(["stopped", {"reason": "exception", "threadId": 9, "allThreadsStopped": true, "text": "não deu"}]),
                json!(["exited", {"exitCode": 3}]),
                json!(["terminated", {}]),
            ]
        );
    }
}
