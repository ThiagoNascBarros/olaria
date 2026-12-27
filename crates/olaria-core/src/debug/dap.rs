//! Debugger: `netcoredbg` in another process, talking over the Debug Adapter Protocol.

use std::{
    collections::HashMap,
    ffi::OsString,
    io::{self, BufReader, Write as _},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, kill_process};
use serde_json::{Value, json};

use super::hot_reload::{Adapter, App, Sources};
use crate::protocol::rpc::{RpcError, read_message, write_message};

const VERSION: &str = "3.2.0-1092";

/// File of the pinned version for this architecture and the SHA-256 published with it.
#[cfg(target_arch = "aarch64")]
const ARCHIVE: (&str, &str) = (
    "netcoredbg-linux-arm64.tar.gz",
    "065ff49badec8a695dbea2de6ab6a330c774a191e426a217ab8cc05250627ccb",
);
#[cfg(not(target_arch = "aarch64"))]
const ARCHIVE: (&str, &str) = (
    "netcoredbg-linux-amd64.tar.gz",
    "080eb3b2d2152465f599d3b33d1ee6e747794e11cc0a3773ec689f5e5f2c5afa",
);

/// `netcoredbg`, downloaded once into the tools folder.
#[derive(Debug, Clone)]
pub struct Netcoredbg {
    dir: PathBuf,
    /// How many debuggers are still letting go of a program.
    leaving: Arc<AtomicUsize>,
}

impl Netcoredbg {
    pub fn new(tools_dir: &Path) -> Self {
        Self { dir: tools_dir.join(format!("netcoredbg-{VERSION}")), leaving: Arc::default() }
    }

    fn program(&self) -> PathBuf {
        self.dir.join("netcoredbg")
    }

    /// The folder with the debugger, which a container mounts to debug inside it.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn is_installed(&self) -> bool {
        self.program().is_file()
    }

    /// Downloads, checks the SHA-256 and extracts. The folder only shows up in place when complete.
    pub fn install(&self) -> io::Result<()> {
        let parent = self.dir.parent().unwrap_or(&self.dir);
        std::fs::create_dir_all(parent)?;
        let temporary = tempfile::tempdir_in(parent)?;
        let (name, expected) = ARCHIVE;
        let archive = temporary.path().join(name);
        let url =
            format!("https://github.com/Samsung/netcoredbg/releases/download/{VERSION}/{name}");
        let mut curl = Command::new("curl");
        // `=https` prevents a redirect from leading to an unencrypted address.
        curl.args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https"]);
        // Gives up on a stalled connection instead of waiting forever.
        curl.args(["--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "30"]);
        run(curl.arg("--output").arg(&archive).arg(url))?;

        let mut check = Command::new("sha256sum")
            .args(["--check", "--status"])
            .current_dir(temporary.path())
            .stdin(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = check.stdin.take() {
            writeln!(stdin, "{expected}  {name}")?;
        }
        if !check.wait()?.success() {
            return Err(io::Error::other("o arquivo baixado não é o esperado"));
        }
        run(Command::new("tar").arg("-xzf").arg(&archive).arg("-C").arg(temporary.path()))?;
        match std::fs::rename(temporary.path().join("netcoredbg"), &self.dir) {
            // Another installation finished first.
            Err(_) if self.is_installed() => Ok(()),
            result => result,
        }
    }

    /// Whether some program is still being let go: attaching to it before the end hangs.
    pub fn is_leaving(&self) -> bool {
        self.leaving.load(Ordering::Relaxed) > 0
    }

    /// Starts the debugger for a program that `dotnet watch` started, to change it while it runs.
    pub fn start_changing(
        &self,
        app: App,
        sources: Sources,
        on_event: impl Fn(DapEvent) + Send + 'static,
    ) -> io::Result<DapClient> {
        let mut command = Command::new(self.program());
        command.args(["--interpreter=mi", "--hot-reload"]);
        let (child, stdin, stdout) = spawn(&mut command)?;
        let (outgoing, requests) = mpsc::channel::<Value>();
        let shared = Shared::new();
        // Both threads bring news: the one that reads and the one that answers.
        let news = Mutex::new(on_event);
        let sink = shared.clone();
        let emit: Arc<dyn Fn(Value) + Send + Sync> = Arc::new(move |message| {
            receive(message, &sink, &|event| {
                news.lock().unwrap_or_else(PoisonError::into_inner)(event);
            });
        });
        let (adapter, events) = Adapter::new(stdin, app, sources, emit.clone());
        thread::spawn(move || adapter.run(&requests));
        let reading = shared.clone();
        thread::spawn(move || {
            events.read(BufReader::new(stdout));
            close(&reading);
            emit(json!({"event": CLOSED}));
        });
        Ok(DapClient::new(child, outgoing, shared, self.leaving.clone()))
    }

    /// Starts the debugger. `on_event` runs on the reader thread, so it should only forward.
    pub fn start(&self, on_event: impl Fn(DapEvent) + Send + 'static) -> io::Result<DapClient> {
        let mut command = Command::new(self.program());
        DapClient::start(command.arg("--interpreter=vscode"), self.leaving.clone(), on_event)
    }

    /// Starts a debugger that runs elsewhere, such as `docker exec` in a container. Its process
    /// IDs are not this machine's, so ending the session never kills one of them here.
    pub fn start_remote(
        &self,
        command: &mut Command,
        on_event: impl Fn(DapEvent) + Send + 'static,
    ) -> io::Result<DapClient> {
        let client = DapClient::start(command, self.leaving.clone(), on_event)?;
        lock(&client.shared).remote = true;
        Ok(client)
    }
}

fn run(command: &mut Command) -> io::Result<()> {
    let output = command.stdin(Stdio::null()).output()?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err(io::Error::other(format!("{}: {message}", command.get_program().to_string_lossy())))
}

/// The program to debug.
#[derive(Debug, Clone, Default)]
pub struct Launch {
    pub program: OsString,
    pub arguments: Vec<OsString>,
    pub folder: PathBuf,
    pub environment: HashMap<String, String>,
    /// Terminal the program uses for input and output, such as `/dev/pts/3`.
    pub terminal: PathBuf,
}

impl Launch {
    /// Arguments of the `launch` request.
    ///
    /// `netcoredbg` does not give the program a terminal, so what gets started is an `sh` that
    /// swaps input and output and becomes the program. `exec` keeps the process, and with it the
    /// debugger.
    pub fn to_json(&self) -> Value {
        let text = |value: &OsString| value.to_string_lossy().into_owned();
        let mut arguments = vec![
            "-c".to_owned(),
            r#"tty=$1; shift; exec "$@" <"$tty" >"$tty" 2>&1"#.to_owned(),
            "sh".to_owned(),
            self.terminal.to_string_lossy().into_owned(),
            text(&self.program),
        ];
        arguments.extend(self.arguments.iter().map(text));
        json!({
            "name": "Olaria",
            "type": "coreclr",
            "program": "/bin/sh",
            "args": arguments,
            "cwd": self.folder,
            "env": self.environment,
            "justMyCode": true,
            "stopAtEntry": false,
        })
    }
}

#[derive(Debug, Clone)]
pub enum DapEvent {
    Event { name: String, body: Value },
    Closed,
}

type Reply = Box<dyn FnOnce(Result<Value, RpcError>) + Send>;

#[derive(Default)]
struct Shared {
    /// `None` after the debugger closed: nobody will reply anymore.
    replies: Option<HashMap<i64, Reply>>,
    /// Debugged process, while it exists.
    debuggee: Option<Pid>,
    /// The debugger runs elsewhere: its process IDs mean nothing here.
    remote: bool,
}

impl Shared {
    fn new() -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self { replies: Some(HashMap::new()), debuggee: None, remote: false }))
    }
}

/// The debugger ended: nobody else gets an answer.
fn close(shared: &Mutex<Shared>) {
    let replies = lock(shared).replies.take();
    for reply in replies.into_iter().flatten().map(|(_, reply)| reply) {
        reply(Err(RpcError::Closed));
    }
}

/// The name of the event for the end of the debugger, between the threads of a client.
const CLOSED: &str = "olaria/closed";

fn spawn(command: &mut Command) -> io::Result<(Child, ChildStdin, ChildStdout)> {
    let mut child =
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    match (child.stdin.take(), child.stdout.take()) {
        (Some(stdin), Some(stdout)) => Ok((child, stdin, stdout)),
        _ => Err(io::Error::other("o processo não expôs entrada e saída")),
    }
}

/// How long the debugger has to let go of a program it was attached to.
const DETACH_TIME: Duration = Duration::from_secs(10);

/// A debug session. Dropping it terminates the debugged program and the debugger, unless the
/// program was already running on its own: then the debugger just lets go of it.
pub struct DapClient {
    outgoing: mpsc::Sender<Value>,
    shared: Arc<Mutex<Shared>>,
    next_id: AtomicI64,
    /// Whether the program outlives the session.
    keeps_debuggee: AtomicBool,
    leaving: Arc<AtomicUsize>,
    child: Option<Child>,
}

impl DapClient {
    fn start(
        command: &mut Command,
        leaving: Arc<AtomicUsize>,
        on_event: impl Fn(DapEvent) + Send + 'static,
    ) -> io::Result<Self> {
        let (child, mut stdin, stdout) = spawn(command)?;
        let (outgoing, queue) = mpsc::channel::<Value>();
        thread::spawn(move || {
            while let Ok(message) = queue.recv() {
                if write_message(&mut stdin, &message).is_err() {
                    break;
                }
            }
        });
        let shared = Shared::new();
        let reading = shared.clone();
        thread::spawn(move || {
            let mut stdout = BufReader::new(stdout);
            while let Ok(Some(message)) = read_message(&mut stdout) {
                receive(message, &reading, &on_event);
            }
            close(&reading);
            on_event(DapEvent::Closed);
        });
        Ok(Self::new(child, outgoing, shared, leaving))
    }

    fn new(
        child: Child,
        outgoing: mpsc::Sender<Value>,
        shared: Arc<Mutex<Shared>>,
        leaving: Arc<AtomicUsize>,
    ) -> Self {
        Self {
            outgoing,
            shared,
            next_id: AtomicI64::new(1),
            keeps_debuggee: AtomicBool::new(false),
            leaving,
            child: Some(child),
        }
    }

    /// The program was running before this session and goes on after it.
    pub fn keep_debuggee(&self) {
        self.keeps_debuggee.store(true, Ordering::Relaxed);
    }

    /// Sends a request. `reply` runs on the reader thread, or right here if the debugger crashed.
    pub fn request(
        &self,
        command: &str,
        arguments: Value,
        reply: impl FnOnce(Result<Value, RpcError>) + Send + 'static,
    ) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut shared = lock(&self.shared);
        let Some(replies) = &mut shared.replies else {
            drop(shared);
            return reply(Err(RpcError::Closed));
        };
        replies.insert(id, Box::new(reply));
        drop(shared);
        let message =
            json!({"seq": id, "type": "request", "command": command, "arguments": arguments});
        // If the write fails, the debugger crashed, and the reader thread rejects what is pending.
        self.outgoing.send(message).ok();
    }
}

impl Drop for DapClient {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else { return };
        if self.keeps_debuggee.load(Ordering::Relaxed) {
            // Killing the debugger would leave the program frozen: it has to let go first.
            self.request("disconnect", json!({"terminateDebuggee": false}), |_| {});
            let leaving = self.leaving.clone();
            leaving.fetch_add(1, Ordering::Relaxed);
            thread::spawn(move || {
                let started = Instant::now();
                while matches!(child.try_wait(), Ok(None)) && started.elapsed() < DETACH_TIME {
                    thread::sleep(Duration::from_millis(20));
                }
                child.kill().ok();
                child.wait().ok();
                leaving.fetch_sub(1, Ordering::Relaxed);
            });
            return;
        }
        // Terminating only the debugger would leave the program running on its own.
        if let Some(debuggee) = lock(&self.shared).debuggee.take() {
            kill_process(debuggee, Signal::KILL).ok();
        }
        child.kill().ok();
        child.wait().ok();
    }
}

fn receive(mut message: Value, shared: &Mutex<Shared>, on_event: &impl Fn(DapEvent)) {
    if message["type"] == "response" {
        let Some(id) = message["request_seq"].as_i64() else { return };
        let reply = lock(shared).replies.as_mut().and_then(|replies| replies.remove(&id));
        let Some(reply) = reply else { return };
        return reply(match message["success"].as_bool() {
            Some(true) => Ok(message["body"].take()),
            _ => {
                let text = message["message"].as_str().unwrap_or("O depurador recusou o pedido.");
                Err(RpcError::Server { code: 0, message: text.to_owned() })
            }
        });
    }
    let Some(name) = message["event"].as_str().map(str::to_owned) else { return };
    let body = message["body"].take();
    match name.as_str() {
        CLOSED => return on_event(DapEvent::Closed),
        "process" => {
            let id = body["systemProcessId"].as_i64().and_then(|id| i32::try_from(id).ok());
            let mut shared = lock(shared);
            if !shared.remote {
                shared.debuggee = id.and_then(Pid::from_raw);
            }
        }
        // After this, the ID may belong to another program.
        "exited" | "terminated" => lock(shared).debuggee = None,
        _ => {}
    }
    on_event(DapEvent::Event { name, body });
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_and_terminal_travel_as_arguments_not_as_shell_text() {
        let launch = Launch {
            program: "/opt/dotnet; rm".into(),
            arguments: vec!["$(x).dll".into()],
            terminal: "/dev/pts/3".into(),
            ..Default::default()
        };
        let arguments = launch.to_json()["args"].clone();
        assert!(!arguments[1].as_str().unwrap().contains("dotnet"));
        assert_eq!(arguments[3], "/dev/pts/3");
        assert_eq!(arguments[4], "/opt/dotnet; rm");
        assert_eq!(arguments[5], "$(x).dll");
    }

    #[test]
    fn requests_after_the_debugger_dies_are_refused() {
        let (events, received) = mpsc::channel();
        let client = DapClient::start(&mut Command::new("true"), Arc::default(), move |event| {
            events.send(event).ok();
        })
        .unwrap();
        assert!(matches!(received.recv().unwrap(), DapEvent::Closed));
        let (replies, reply) = mpsc::channel();
        client.request("threads", Value::Null, move |result| {
            replies.send(result).ok();
        });
        assert!(matches!(reply.recv().unwrap(), Err(RpcError::Closed)));
    }
}
