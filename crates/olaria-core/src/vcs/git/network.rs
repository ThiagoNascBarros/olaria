//! Operations with a server: they tell their progress, may ask for a password and can be
//! cancelled.

use std::{
    io::{self, Read as _},
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::Duration,
};

use rustix::process::{Pid, Signal, kill_process_group};

use super::{
    Askpass, GitError, Progress, Repository, check_address, command, progress::Lines, spawn_error,
    with_input,
};

/// How long the programs have to clean up after being asked to stop.
const GRACE: Duration = Duration::from_secs(3);

/// Stops the operation it was given to.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<Mutex<Running>>);

#[derive(Debug, Default)]
struct Running {
    cancelled: bool,
    /// The group with Git and what it started.
    group: Option<Pid>,
}

impl Cancel {
    fn with<R>(&self, act: impl FnOnce(&mut Running) -> R) -> R {
        act(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn is_cancelled(&self) -> bool {
        self.with(|running| running.cancelled)
    }

    pub fn cancel(&self) {
        let group = self.with(|running| {
            running.cancelled = true;
            running.group.inspect(|group| {
                kill_process_group(*group, Signal::TERM).ok();
            })
        });
        let Some(group) = group else { return };
        let this = self.clone();
        thread::spawn(move || {
            thread::sleep(GRACE);
            this.with(|running| {
                if running.group == Some(group) {
                    kill_process_group(group, Signal::KILL).ok();
                }
            });
        });
    }
}

/// How an operation talks to who asked for it.
pub struct Network {
    pub cancel: Cancel,
    /// Without it, an operation that needs a password fails.
    pub askpass: Option<Askpass>,
    pub on_progress: Box<dyn Fn(Progress) + Send + Sync>,
}

impl Network {
    /// Progress goes nowhere and nothing can be asked.
    pub fn silent() -> Self {
        Self { cancel: Cancel::default(), askpass: None, on_progress: Box::new(|_| {}) }
    }

    /// Copies a repository to `folder`, which must not exist or must be empty. A copy that did not
    /// finish is deleted.
    pub fn clone_repository(&self, address: &str, folder: &Path) -> Result<(), GitError> {
        check_address(address).map_err(|error| GitError::Failed(error.into()))?;
        let existed = folder.exists();
        if existed && !std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none()) {
            let folder = folder.display();
            return Err(GitError::Failed(format!("{folder} já existe e não está vazia.")));
        }
        let parent = folder.parent().unwrap_or(folder);
        std::fs::create_dir_all(parent)?;
        let mut git = command(parent);
        git.args(["clone", "--progress", "--"]).arg(address.trim()).arg(folder);
        let result = self.run(git);
        if result.is_err() {
            // Git cleans up by itself, except when it does not get the time to.
            remove_partial(folder, existed);
        }
        result
    }

    /// Runs Git in a session of its own: nothing it starts can ask in the terminal Olaria came from.
    fn run(&self, git: Command) -> Result<(), GitError> {
        let mut detached = Command::new("setsid");
        detached.arg("--wait").arg(git.get_program());
        // A server that goes silent does not hold the operation forever.
        detached.args(["-c", "http.lowSpeedLimit=1", "-c", "http.lowSpeedTime=60"]);
        detached.args(git.get_args());
        for (name, value) in git.get_envs() {
            if let Some(value) = value {
                detached.env(name, value);
            }
        }
        // The progress and the reasons for failure are recognized by their text.
        detached.env("LC_ALL", "C").stdin(std::process::Stdio::null());
        detached.current_dir(git.get_current_dir().unwrap_or(Path::new("/")));
        if let Some(askpass) = &self.askpass {
            askpass.apply(&mut detached);
        }
        let (mut reader, writer) = io::pipe()?;
        detached.stdout(writer.try_clone()?).stderr(writer);
        let mut child = self.cancel.with(|running| {
            if running.cancelled {
                return Err(GitError::Cancelled);
            }
            let child = detached.spawn().map_err(spawn_error)?;
            running.group = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
            Ok(child)
        })?;
        // It holds the writing side, and the reading only ends when nobody does.
        drop(detached);

        let mut lines = Lines::default();
        let mut said = Vec::new();
        let mut bytes = [0; 4096];
        let mut keep = |line: String| match Progress::parse(&line) {
            Some(progress) => (self.on_progress)(progress),
            None => said.push(line),
        };
        while let Ok(count @ 1..) = reader.read(&mut bytes) {
            lines.push(bytes.get(..count).unwrap_or_default()).into_iter().for_each(&mut keep);
        }
        lines.finish().into_iter().for_each(&mut keep);
        let status = child.wait();
        let cancelled = self.cancel.with(|running| {
            running.group = None;
            running.cancelled
        });
        finish(status?, cancelled, &said)
    }
}

fn finish(status: ExitStatus, cancelled: bool, said: &[String]) -> Result<(), GitError> {
    match (status.success(), cancelled) {
        (true, _) => Ok(()),
        (false, true) => Err(GitError::Cancelled),
        (false, false) => Err(explain(said)),
    }
}

fn remove_partial(folder: &Path, existed: bool) {
    if existed {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        for path in entries.map(|entry| entry.path()) {
            match path.is_dir() && !path.is_symlink() {
                true => std::fs::remove_dir_all(path).ok(),
                false => std::fs::remove_file(path).ok(),
            };
        }
    } else {
        std::fs::remove_dir_all(folder).ok();
    }
}

/// The common reasons for failure, in the user's language, or what Git said.
fn explain(said: &[String]) -> GitError {
    let text = said.join("\n");
    let has = |part: &str| text.contains(part);
    let known = if has("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        "A identidade do servidor não é mais a que você confiou antes. Alguém pode estar no meio \
         da conexão: confirme com quem cuida do servidor antes de continuar."
    } else if has("Host key verification failed") {
        "A identidade do servidor não foi confirmada."
    } else if has("[rejected]") || has("[remote rejected]") {
        match has("fetch first") || has("non-fast-forward") {
            true => return GitError::Rejected,
            false => return GitError::Failed(without_hints(said)),
        }
    } else if has("Authentication failed") || has("could not read Password") {
        "O servidor não aceitou o usuário ou a senha."
    } else if has("could not read Username") {
        "O servidor pede usuário e senha."
    } else if has("Permission denied (publickey") {
        "O servidor não aceitou a sua chave SSH."
    } else if has("Could not resolve host") {
        "O servidor não foi encontrado. Confira o endereço e a conexão."
    } else if has("Operation too slow") {
        "O servidor demorou demais para responder."
    } else if has("Automatic merge failed") || has("could not apply") {
        "As alterações do servidor e as suas mexem nas mesmas linhas. Resolva os conflitos no \
         painel Git."
    } else if has("Applying autostash resulted in conflicts") {
        "O que ainda não estava em um commit entrou em conflito com o que veio e ficou em \
         Guardados."
    } else {
        return GitError::Failed(without_hints(said));
    };
    GitError::Failed(known.into())
}

fn without_hints(said: &[String]) -> String {
    let lines = said.iter().map(String::as_str);
    let lines: Vec<_> =
        lines.filter(|it| !it.starts_with("hint:") && !it.starts_with("Cloning into")).collect();
    lines.join("\n")
}

impl Repository {
    pub(super) fn on_network(&self, network: &Network, arguments: &[&str]) -> Result<(), GitError> {
        let mut git = command(&self.root);
        git.args(arguments);
        network.run(git)
    }

    /// `prune` forgets the server's branches that are no longer there.
    pub fn fetch(&self, network: &Network, prune: bool) -> Result<(), GitError> {
        self.on_network(network, &["fetch", "--progress", "--all", prune_option(prune)])
    }

    /// Brings what is on the server and joins it with what is here, or puts what is here on top of
    /// it with `rebase`.
    pub fn pull(&self, network: &Network, rebase: bool, prune: bool) -> Result<(), GitError> {
        let mut arguments = vec!["pull", "--progress", prune_option(prune)];
        if rebase {
            arguments.extend(["--rebase", "--autostash"]);
        } else if self.run(["config", "--get", "pull.rebase"]).is_err() {
            // Without either, Git refuses to choose when both sides have commits.
            arguments.push("--no-rebase");
        }
        self.on_network(network, &arguments)
    }

    pub fn push(&self, network: &Network, has_upstream: bool) -> Result<(), GitError> {
        if has_upstream {
            return self.on_network(network, &["push", "--progress"]);
        }
        let remote = self.main_remote()?;
        self.on_network(network, &["push", "--progress", "--set-upstream", &remote, "HEAD"])
    }
}

fn prune_option(prune: bool) -> &'static str {
    if prune { "--prune" } else { "--no-prune" }
}

/// Whether Git, in this folder, has a program that keeps passwords for this address.
pub fn keeps_credentials(folder: &Path, address: &str) -> bool {
    let arguments = ["config", "--get-urlmatch", "credential.helper", address];
    let output = command(folder).args(arguments).output();
    output.is_ok_and(|output| output.status.success() && !output.stdout.trim_ascii().is_empty())
}

/// Takes a password that was typed out of where Git, in this folder, keeps them.
pub fn forget_credential(
    folder: &Path,
    address: &str,
    username: &str,
    password: &str,
) -> Result<(), GitError> {
    if [address, username, password].iter().any(|text| text.contains(['\n', '\0'])) {
        return Ok(());
    }
    let mut git = command(folder);
    git.args(["credential", "reject"]);
    let input = format!("url={address}\nusername={username}\npassword={password}\n\n");
    with_input(git, input.as_bytes()).map(drop)
}

/// Where a clone goes when the user does not choose.
pub fn default_clone_folder(home: &Path) -> PathBuf {
    home.join("source/repos")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{super::testing::Sandbox, *};

    fn said(text: &str) -> String {
        explain(&text.lines().map(str::to_owned).collect::<Vec<_>>()).to_string()
    }

    #[test]
    fn failures_are_explained() {
        assert!(said("fatal: Authentication failed for 'https://x/'").contains("usuário"));
        assert!(said("fatal: unable to access: Could not resolve host: x").contains("encontrado"));
        assert_eq!(said("hint: tente\nfatal: outra coisa"), "fatal: outra coisa");
        let rejected = explain(&[" ! [rejected] main -> main (fetch first)".to_owned()]);
        assert!(matches!(rejected, GitError::Rejected));
        let refused = " ! [remote rejected] main -> main (pre-receive hook declined)";
        assert!(said(refused).contains("pre-receive"));
    }

    /// A clone of the server of `sandbox`, with Ana as the author.
    fn clone_of(server: &Path) -> (tempfile::TempDir, Repository) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("a/loja");
        Network::silent().clone_repository(server.to_str().unwrap(), &folder).unwrap();
        let repository = Repository::find(&folder).unwrap().unwrap();
        for (name, value) in
            [("user.name", "Ana"), ("user.email", "ana@example.com"), ("commit.gpgsign", "false")]
        {
            repository.run(["config", name, value]).unwrap();
        }
        (dir, repository)
    }

    fn commit(repository: &Repository, name: &str, text: &str) {
        fs::write(repository.root().join(name), text).unwrap();
        repository.stage(&[name.into()]).unwrap();
        repository.commit(name).unwrap();
    }

    #[test]
    fn clones_with_progress_and_keeps_both_sides_together() {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "um\n", "Início");
        let server = sandbox.with_server();
        let address = format!("file://{}", server.path().display());
        let stages = Arc::new(Mutex::new(Vec::new()));
        let seen = stages.clone();
        let network = Network {
            on_progress: Box::new(move |it| seen.lock().unwrap().push(it.stage)),
            ..Network::silent()
        };
        let dir = tempfile::tempdir().unwrap();
        network.clone_repository(&address, &dir.path().join("b")).unwrap();
        assert!(stages.lock().unwrap().contains(&"Recebendo objetos"));
        let error = network.clone_repository(&address, &dir.path().join("b")).unwrap_err();
        assert!(error.to_string().contains("não está vazia"));
        assert!(network.clone_repository("/nada", &dir.path().join("c")).is_err());
        assert!(!dir.path().join("c").exists());

        let quiet = Network::silent();
        let (_other, other) = clone_of(server.path());
        commit(&other, "b.cs", "deles\n");
        other.push(&quiet, true).unwrap();
        let git = &sandbox.repository;
        commit(git, "c.cs", "nosso\n");
        assert!(matches!(git.push(&quiet, true), Err(GitError::Rejected)));
        git.pull(&quiet, true, true).unwrap();
        let subjects: Vec<_> = git.log(9).unwrap().into_iter().map(|it| it.subject).collect();
        assert_eq!(subjects, ["c.cs", "b.cs", "Início"]);
        git.push(&quiet, true).unwrap();

        commit(&other, "d.cs", "deles\n");
        other.pull(&quiet, false, true).unwrap();
        assert_eq!(other.status().unwrap().ahead, 2);
        assert!(other.log(1).unwrap()[0].subject.starts_with("Merge"));
        other.push(&quiet, true).unwrap();

        // Both sides changed the same line.
        commit(git, "d.cs", "nosso\n");
        let error = git.pull(&quiet, false, true).unwrap_err();
        assert!(error.to_string().contains("conflitos"), "{error}");
        assert_eq!(git.status().unwrap().conflicts.len(), 1);
    }

    #[test]
    fn branches_that_left_the_server_are_forgotten() {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "um\n", "Início");
        let server = sandbox.with_server();
        let git = &sandbox.repository;
        let quiet = Network::silent();
        git.create_branch(&crate::vcs::git::NewBranch {
            name: "x".into(),
            base: String::new(),
            checkout: true,
        })
        .unwrap();
        git.push(&quiet, false).unwrap();
        assert_eq!(git.status().unwrap().upstream.as_deref(), Some("origin/x"));
        let (_other, other) = clone_of(server.path());
        other.run(["push", "origin", "--delete", "x"]).unwrap();
        let has = || git.references().unwrap().remote.iter().any(|it| it.name == "x");
        git.fetch(&quiet, false).unwrap();
        assert!(has());
        git.fetch(&quiet, true).unwrap();
        assert!(!has());
    }

    #[test]
    fn cancelling_a_clone_leaves_nothing_behind() {
        // Accepts the connection and never answers.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("git://127.0.0.1:{}/loja", silent.local_addr().unwrap().port());
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("loja");
        let network = Network::silent();
        let cancel = network.cancel.clone();
        let cloning = thread::spawn(move || network.clone_repository(&address, &folder));
        let _connection = silent.accept().unwrap();
        cancel.cancel();
        assert!(matches!(cloning.join().unwrap(), Err(GitError::Cancelled)));
        assert!(!dir.path().join("loja").exists());
    }
}
