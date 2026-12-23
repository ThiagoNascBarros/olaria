//! What Git and SSH ask in the middle of an operation: user, password, passphrase of a key and
//! whether to trust a server.
//!
//! Both run a program to ask (`GIT_ASKPASS` and `SSH_ASKPASS`), with the question as its argument.
//! That program is Olaria itself, started with [`SOCKET`] in the environment: it passes the
//! question to the open window through a socket that only this user can reach.

use std::{
    env, fmt,
    io::{self, Read as _, Write as _},
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

/// Environment variable with the address of the window that asked for the operation.
pub const SOCKET: &str = "OLARIA_ASKPASS";

/// More than any question.
const MAX_QUESTION: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    Username {
        url: String,
    },
    Password {
        /// Without the user.
        url: String,
        username: Option<String>,
    },
    /// Of an SSH key.
    Passphrase {
        key: String,
    },
    /// First connection to an SSH server.
    Trust {
        host: String,
        fingerprint: String,
    },
    /// Anything else; the answer is kept hidden while typed.
    Other(String),
}

impl Question {
    fn parse(prompt: &str) -> Self {
        let quoted = |start: &str| {
            let rest = prompt.strip_prefix(start)?;
            Some(rest.split_once('\'')?.0.to_owned())
        };
        if let Some(url) = quoted("Username for '") {
            return Self::Username { url };
        }
        if let Some(url) = quoted("Password for '") {
            let (scheme, rest) = url.split_once("://").unwrap_or(("https", &url));
            let (username, place) = match rest.rsplit_once('@') {
                Some((username, place)) => (Some(username.to_owned()), place),
                None => (None, rest),
            };
            return Self::Password { url: format!("{scheme}://{place}"), username };
        }
        if let Some(key) = quoted("Enter passphrase for key '") {
            return Self::Passphrase { key };
        }
        if let Some(target) = prompt.trim_end().strip_suffix("'s password:")
            && let Some((username, host)) = target.rsplit_once('@')
        {
            let username = Some(username.trim_start_matches('(').to_owned());
            return Self::Password { url: format!("ssh://{host}"), username };
        }
        if let Some(host) = quoted("The authenticity of host '") {
            // `github.com (140.82.121.4)`: the name is what the user knows.
            let host = host.split(' ').next().unwrap_or(&host).to_owned();
            let line = prompt.lines().find(|line| line.contains("key fingerprint is"));
            let line = line.unwrap_or_default().trim_end_matches('.');
            return Self::Trust { host, fingerprint: line.replace(" key fingerprint is", "") };
        }
        Self::Other(prompt.trim().to_owned())
    }
}

/// A question waiting for its [`Reply`].
#[derive(Debug)]
pub struct Request {
    pub question: Question,
    pub reply: Reply,
}

/// Dropped without an answer, Git gives up.
pub struct Reply(UnixStream);

impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Reply")
    }
}

impl Reply {
    pub fn send(mut self, answer: &str) {
        // If the program that asked is gone, so is the operation, which says so by itself.
        self.0.write_all(format!("+{answer}").as_bytes()).ok();
    }
}

/// Receives the questions of the operations while it exists.
pub struct Askpass {
    program: PathBuf,
    socket: PathBuf,
    closed: Arc<AtomicBool>,
    /// Only this user can enter it.
    _dir: tempfile::TempDir,
}

impl Askpass {
    /// `program` is Olaria's executable; `ask` runs in another thread.
    pub fn start(program: PathBuf, ask: impl Fn(Request) + Send + 'static) -> io::Result<Self> {
        let runtime = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let runtime = runtime.filter(|it| it.is_dir()).unwrap_or_else(env::temp_dir);
        let dir = tempfile::Builder::new().prefix("olaria-").tempdir_in(runtime)?;
        let socket = dir.path().join("perguntas");
        let listener = UnixListener::bind(&socket)?;
        let closed = Arc::new(AtomicBool::new(false));
        let is_closed = closed.clone();
        thread::Builder::new().name("askpass".into()).spawn(move || {
            for stream in listener.incoming() {
                if is_closed.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(request) = stream.ok().and_then(|stream| read_request(stream).ok()) {
                    ask(request);
                }
            }
        })?;
        Ok(Self { program, socket, closed, _dir: dir })
    }

    /// Makes Git and SSH ask here.
    pub(super) fn apply(&self, git: &mut Command) {
        git.env(SOCKET, &self.socket)
            .env("GIT_ASKPASS", &self.program)
            .env("SSH_ASKPASS", &self.program)
            // Even with a terminal, which would be the one Olaria was started from.
            .env("SSH_ASKPASS_REQUIRE", "force");
        if env::var_os("DISPLAY").is_none() {
            // OpenSSH before 8.4 only asks this way with a display.
            git.env("DISPLAY", ":0");
        }
    }
}

impl Drop for Askpass {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        // Wakes the thread, which is waiting for a connection.
        UnixStream::connect(&self.socket).ok();
    }
}

fn read_request(stream: UnixStream) -> io::Result<Request> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut prompt = String::new();
    (&stream).take(MAX_QUESTION).read_to_string(&mut prompt)?;
    Ok(Request { question: Question::parse(&prompt), reply: Reply(stream) })
}

/// The program's side: takes the question to the window. `None` if it was refused.
pub fn ask(socket: &Path, prompt: &str) -> Option<String> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.write_all(prompt.as_bytes()).ok()?;
    stream.shutdown(Shutdown::Write).ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    answer.strip_prefix('+').map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_what_git_and_ssh_ask() {
        assert_eq!(
            Question::parse("Username for 'https://github.com': "),
            Question::Username { url: "https://github.com".into() }
        );
        assert_eq!(
            Question::parse("Password for 'https://ana@loja.com@git.empresa.com': "),
            Question::Password {
                url: "https://git.empresa.com".into(),
                username: Some("ana@loja.com".into())
            }
        );
        assert_eq!(
            Question::parse("Enter passphrase for key '/home/ana/.ssh/id_ed25519': "),
            Question::Passphrase { key: "/home/ana/.ssh/id_ed25519".into() }
        );
        assert_eq!(
            Question::parse("ana@servidor's password: "),
            Question::Password { url: "ssh://servidor".into(), username: Some("ana".into()) }
        );
        assert_eq!(
            Question::parse(
                "The authenticity of host 'github.com (140.82.121.4)' can't be established.\n\
                 ED25519 key fingerprint is SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU.\n\
                 This key is not known by any other names.\n\
                 Are you sure you want to continue connecting (yes/no/[fingerprint])? "
            ),
            Question::Trust {
                host: "github.com".into(),
                fingerprint: "ED25519 SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU".into()
            }
        );
        assert_eq!(Question::parse("Código: "), Question::Other("Código:".into()));
    }

    #[test]
    fn questions_travel_to_the_window_and_back() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let askpass = Askpass::start("/x".into(), move |request| sender.send(request).unwrap());
        let askpass = askpass.unwrap();
        let ask_there = |prompt: &'static str| {
            let socket = askpass.socket.clone();
            thread::spawn(move || ask(&socket, prompt))
        };
        let asking = ask_there("Username for 'https://x': ");
        let request = receiver.recv().unwrap();
        assert_eq!(request.question, Question::Username { url: "https://x".into() });
        request.reply.send("ana");
        assert_eq!(asking.join().unwrap().as_deref(), Some("ana"));

        let asking = ask_there("Password for 'https://x': ");
        drop(receiver.recv().unwrap());
        assert_eq!(asking.join().unwrap(), None);

        let socket = askpass.socket.clone();
        drop(askpass);
        assert!(!socket.exists());
        assert_eq!(ask(&socket, "?"), None);
    }
}
