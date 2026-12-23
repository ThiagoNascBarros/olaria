//! Holds the program before its first line, so that the debugger attaches in time.
//!
//! `dotnet watch` starts several .NET processes, and all of them wait here. The one that has the
//! pipe for the changes in its environment is the program; the others go on right away.

use std::{
    io::{self, Read as _},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use super::agent::Greeting;
use crate::diagnostics::ipc::{self, RESUME_RUNTIME, SET_VARIABLE, ask};

/// Where `dotnet watch` waits for whoever applies the changes.
const PIPE: &str = "DOTNET_WATCH_HOTRELOAD_NAMEDPIPE_NAME";
/// The libraries that run before the program, separated by `:`.
const HOOKS: &str = "DOTNET_STARTUP_HOOKS";
/// The one that `dotnet watch` puts there to apply the changes.
const PIECE: &str = "Microsoft.Extensions.DotNetDeltaApplier.dll";
/// The runtime says who it is: a magic text, an identifier, the process and two spare bytes.
const RUNTIME_GREETING: usize = 34;
const WAIT: Duration = Duration::from_secs(10);

/// The program, held before its first line.
pub struct App {
    pub process: i64,
    pub pipe: String,
    pub greeting: Greeting,
    /// One connection for each request.
    connections: mpsc::Receiver<UnixStream>,
}

impl App {
    fn ask(&self, command: (u8, u8), payload: &[u8]) -> io::Result<()> {
        let mut stream = self.connections.recv_timeout(WAIT).map_err(io::Error::other)?;
        stream.set_read_timeout(Some(WAIT))?;
        ask(&mut stream, command, payload).map(|_| ())
    }

    /// Takes the pipe from the program: Olaria is the one that applies the changes.
    pub(super) fn take_pipe(&self) -> io::Result<()> {
        let mut payload = ipc::text(PIPE);
        payload.extend(ipc::text(""));
        self.ask(SET_VARIABLE, &payload)
    }

    pub(super) fn resume(&self) -> io::Result<()> {
        self.ask(RESUME_RUNTIME, &[])
    }
}

/// The socket where the processes wait. Dropping it closes it.
pub struct Port {
    folder: tempfile::TempDir,
    closing: Arc<AtomicBool>,
}

impl Port {
    /// `on_app` runs on the thread of the socket each time the program starts.
    pub fn open(on_app: impl Fn(App) + Send + 'static) -> io::Result<Self> {
        let folder = tempfile::tempdir()?;
        let listener = UnixListener::bind(folder.path().join("porta"))?;
        let closing = Arc::new(AtomicBool::new(false));
        let is_closing = closing.clone();
        thread::spawn(move || {
            let mut current: Option<(i64, String, mpsc::Sender<UnixStream>)> = None;
            for stream in listener.incoming().flatten() {
                if is_closing.load(Ordering::Relaxed) {
                    return;
                }
                let Ok((process, mut stream)) = greeting(stream) else { continue };
                if let Some((_, _, sender)) = current.as_ref().filter(|(id, ..)| *id == process) {
                    sender.send(stream).ok();
                    continue;
                }
                let is_new = |pipe: &String| current.as_ref().is_none_or(|(_, it, _)| it != pipe);
                let Some(pipe) = pipe_of(process).filter(is_new) else {
                    // A build, `dotnet run` or something the program started.
                    ask(&mut stream, RESUME_RUNTIME, &[]).ok();
                    continue;
                };
                let (sender, connections) = mpsc::channel();
                sender.send(stream).ok();
                current = Some((process, pipe.clone(), sender));
                let greeting = greeting_of(process);
                on_app(App { process, pipe, greeting, connections });
            }
        });
        Ok(Self { folder, closing })
    }

    fn path(&self) -> PathBuf {
        self.folder.path().join("porta")
    }

    /// What `dotnet watch` needs in its environment.
    pub fn environment(&self) -> (String, String) {
        ("DOTNET_DiagnosticPorts".into(), format!("{},suspend", self.path().display()))
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Relaxed);
        // Wakes up the thread, which is waiting for a connection.
        UnixStream::connect(self.path()).ok();
    }
}

fn greeting(mut stream: UnixStream) -> io::Result<(i64, UnixStream)> {
    stream.set_read_timeout(Some(WAIT))?;
    let mut bytes = [0; RUNTIME_GREETING];
    stream.read_exact(&mut bytes)?;
    let process = bytes[24..32].first_chunk().map_or(0, |bytes| i64::from_le_bytes(*bytes));
    Ok((process, stream))
}

fn pipe_of(process: i64) -> Option<String> {
    variable_of(process, PIPE).filter(|pipe| !pipe.is_empty())
}

fn greeting_of(process: i64) -> Greeting {
    let hooks = variable_of(process, HOOKS).unwrap_or_default();
    let piece = hooks.split(':').find(|hook| hook.ends_with(PIECE));
    let piece = piece.and_then(|piece| std::fs::read(piece).ok());
    piece.map_or(Greeting::WithProcess, |piece| Greeting::of(&piece))
}

fn variable_of(process: i64, name: &str) -> Option<String> {
    let environment = std::fs::read(format!("/proc/{process}/environ")).ok()?;
    let mut variables = environment.split(|byte| *byte == 0);
    let value = variables.find_map(|it| it.strip_prefix(format!("{name}=").as_bytes()))?;
    Some(String::from_utf8_lossy(value).into_owned())
}

/// The Unix socket of a .NET named pipe.
pub(super) fn socket_of(pipe: &str) -> PathBuf {
    match Path::new(pipe).is_absolute() {
        true => pipe.into(),
        false => std::env::temp_dir().join(format!("CoreFxPipe_{pipe}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn greet(port: &Port, process: u64) -> UnixStream {
        let mut stream = UnixStream::connect(port.path()).unwrap();
        let mut bytes = b"ADVR_V1\0".to_vec();
        bytes.extend([0; 16]);
        bytes.extend(process.to_le_bytes());
        bytes.extend([0; 2]);
        stream.write_all(&bytes).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        stream
    }

    fn command(stream: &mut UnixStream) -> (u8, u8) {
        let mut header = [0; 20];
        stream.read_exact(&mut header).unwrap();
        let size = usize::from(u16::from_le_bytes([header[14], header[15]]));
        stream.read_exact(&mut vec![0; size - 20]).unwrap();
        stream.write_all(b"DOTNET_IPC_V1\0\x14\0\xFF\0\0\0").unwrap();
        (header[16], header[17])
    }

    #[test]
    fn holds_only_the_program() {
        let (sender, apps) = mpsc::channel();
        let port = Port::open(move |app| sender.send(app).unwrap()).unwrap();
        let mut program =
            std::process::Command::new("sleep").arg("60").env(PIPE, "canal").spawn().unwrap();
        let mut tool = greet(&port, std::process::id().into());
        assert_eq!(command(&mut tool), RESUME_RUNTIME);

        let mut first = greet(&port, program.id().into());
        let app = apps.recv_timeout(WAIT).unwrap();
        assert_eq!((app.process, app.pipe.as_str()), (i64::from(program.id()), "canal"));
        let taking = thread::spawn(move || app.take_pipe().map(|()| app).unwrap());
        assert_eq!(command(&mut first), SET_VARIABLE);
        let app = taking.join().unwrap();
        let mut second = greet(&port, program.id().into());
        let resuming = thread::spawn(move || app.resume().unwrap());
        assert_eq!(command(&mut second), RESUME_RUNTIME);
        resuming.join().unwrap();
        program.kill().unwrap();
        program.wait().unwrap();
    }
}
