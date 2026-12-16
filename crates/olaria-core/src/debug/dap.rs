//! Depurador: o `netcoredbg` em outro processo, conversando pelo Debug Adapter Protocol.

use std::{
    collections::HashMap,
    ffi::OsString,
    io::{self, BufReader, Write as _},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicI64, Ordering},
        mpsc,
    },
    thread,
};

use rustix::process::{Pid, Signal, kill_process};
use serde_json::{Value, json};

use crate::protocol::rpc::{RpcError, read_message, write_message};

const VERSION: &str = "3.2.0-1092";

/// Arquivo da versão fixa para esta arquitetura e o SHA-256 publicado com ela.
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

/// O `netcoredbg`, baixado uma vez para a pasta de ferramentas.
#[derive(Debug, Clone)]
pub struct Netcoredbg {
    dir: PathBuf,
}

impl Netcoredbg {
    pub fn new(tools_dir: &Path) -> Self {
        Self { dir: tools_dir.join(format!("netcoredbg-{VERSION}")) }
    }

    fn program(&self) -> PathBuf {
        self.dir.join("netcoredbg")
    }

    pub fn is_installed(&self) -> bool {
        self.program().is_file()
    }

    /// Baixa, confere o SHA-256 e extrai. A pasta só aparece no lugar certo quando está completa.
    pub fn install(&self) -> io::Result<()> {
        let parent = self.dir.parent().unwrap_or(&self.dir);
        std::fs::create_dir_all(parent)?;
        let temporary = tempfile::tempdir_in(parent)?;
        let (name, expected) = ARCHIVE;
        let archive = temporary.path().join(name);
        let url =
            format!("https://github.com/Samsung/netcoredbg/releases/download/{VERSION}/{name}");
        let mut curl = Command::new("curl");
        // `=https` impede que um redirecionamento leve a um endereço sem criptografia.
        curl.args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https"]);
        // Desiste de uma conexão parada, em vez de esperar para sempre.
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
            // Outra instalação terminou antes.
            Err(_) if self.is_installed() => Ok(()),
            result => result,
        }
    }

    /// Inicia o depurador. `on_event` roda na thread de leitura, então deve só repassar.
    pub fn start(&self, on_event: impl Fn(DapEvent) + Send + 'static) -> io::Result<DapClient> {
        DapClient::start(Command::new(self.program()).arg("--interpreter=vscode"), on_event)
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

/// O programa a depurar.
#[derive(Debug, Clone, Default)]
pub struct Launch {
    pub program: OsString,
    pub arguments: Vec<OsString>,
    pub folder: PathBuf,
    pub environment: HashMap<String, String>,
    /// Terminal que o programa usa como entrada e saída, como `/dev/pts/3`.
    pub terminal: PathBuf,
}

impl Launch {
    /// Argumentos do pedido `launch`.
    ///
    /// O `netcoredbg` não oferece um terminal ao programa, então quem é iniciado é um `sh` que
    /// troca a entrada e a saída e vira o programa. O `exec` mantém o processo, e com ele o
    /// depurador.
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
    /// `None` depois que o depurador fechou: ninguém mais vai responder.
    replies: Option<HashMap<i64, Reply>>,
    /// Processo depurado, enquanto existe.
    debuggee: Option<Pid>,
}

/// Uma sessão de depuração. Descartar encerra o programa depurado e o depurador.
pub struct DapClient {
    outgoing: mpsc::Sender<Value>,
    shared: Arc<Mutex<Shared>>,
    next_id: AtomicI64,
    child: Child,
}

impl DapClient {
    fn start(
        command: &mut Command,
        on_event: impl Fn(DapEvent) + Send + 'static,
    ) -> io::Result<Self> {
        let mut child =
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("o processo não expôs entrada e saída"));
        };
        let (outgoing, queue) = mpsc::channel::<Value>();
        thread::spawn(move || {
            while let Ok(message) = queue.recv() {
                if write_message(&mut stdin, &message).is_err() {
                    break;
                }
            }
        });
        let shared = Arc::new(Mutex::new(Shared { replies: Some(HashMap::new()), debuggee: None }));
        let reading = shared.clone();
        thread::spawn(move || {
            let mut stdout = BufReader::new(stdout);
            while let Ok(Some(message)) = read_message(&mut stdout) {
                receive(message, &reading, &on_event);
            }
            let replies = lock(&reading).replies.take();
            for reply in replies.into_iter().flatten().map(|(_, reply)| reply) {
                reply(Err(RpcError::Closed));
            }
            on_event(DapEvent::Closed);
        });
        Ok(Self { outgoing, shared, next_id: AtomicI64::new(1), child })
    }

    /// Envia um pedido. `reply` roda na thread de leitura, ou já aqui se o depurador caiu.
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
        // Se a escrita falhar, o depurador caiu, e a thread de leitura recusa o que ficou pendente.
        self.outgoing.send(message).ok();
    }
}

impl Drop for DapClient {
    fn drop(&mut self) {
        // Encerrar só o depurador deixaria o programa rodando sozinho.
        if let Some(debuggee) = lock(&self.shared).debuggee.take() {
            kill_process(debuggee, Signal::KILL).ok();
        }
        self.child.kill().ok();
        self.child.wait().ok();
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
        "process" => {
            let id = body["systemProcessId"].as_i64().and_then(|id| i32::try_from(id).ok());
            lock(shared).debuggee = id.and_then(Pid::from_raw);
        }
        // Depois disto o número pode ser de outro programa.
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
        let client = DapClient::start(&mut Command::new("true"), move |event| {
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
