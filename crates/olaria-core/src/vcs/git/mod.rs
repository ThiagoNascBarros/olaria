//! Git through the system `git` program, so the user's credentials and configuration apply.

use std::{
    ffi::{OsStr, OsString},
    io::{self, Write as _},
    os::unix::ffi::OsStrExt as _,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

mod blame;
mod compare;
mod graph;
mod hunks;
mod log;
mod model;
mod parse;
mod refs;
mod show;
mod stash;
#[cfg(test)]
mod testing;

pub use blame::{Blame, History};
pub use compare::{Comparison, MAX_COMPARE_SIZE, Side, compare_files, count_changes};
pub use graph::{Edge, Graph, GraphRow};
pub use hunks::{Block, LineAction, Lines, blocks};
pub use log::{LogEntry, LogMatch, LogQuery, LogScope};
pub use model::*;
use parse::{parse_branches, parse_log, parse_status};
pub use refs::{LocalBranch, References, RemoteBranch, Tag};
pub use show::CommitDetails;
pub use stash::{Stash, StashScope};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    root: PathBuf,
}

impl Repository {
    /// Repository that contains `folder`. `None` if there is none.
    pub fn find(folder: &Path) -> Result<Option<Self>, GitError> {
        let mut git = command(folder);
        // In English, to tell "no repository" apart from other reasons for refusal.
        let output = git.env("LC_ALL", "C").args(["rev-parse", "--show-toplevel"]).output();
        match check(output) {
            Ok(path) => {
                let path = path.strip_suffix(b"\n").unwrap_or(&path);
                Ok(Some(Self { root: PathBuf::from(OsStr::from_bytes(path)) }))
            }
            Err(GitError::Failed(text)) if text.contains("not a git repository") => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn create(folder: &Path) -> Result<Self, GitError> {
        check(command(folder).arg("init").output())?;
        Self::find(folder)?.ok_or_else(|| GitError::Failed("O repositório não foi criado.".into()))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn run<I, S>(&self, arguments: I) -> Result<Vec<u8>, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        check(command(&self.root).args(arguments).output())
    }

    fn run_on(&self, arguments: &[&str], paths: &[PathBuf]) -> Result<(), GitError> {
        if paths.is_empty() {
            return Ok(());
        }
        // Through stdin, because thousands of paths would not fit in the arguments.
        let mut input = Vec::new();
        for path in paths {
            input.extend_from_slice(path.as_os_str().as_bytes());
            input.push(0);
        }
        let mut git = command(&self.root);
        git.args(arguments).args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        with_input(git, &input).map(drop)
    }

    pub fn status(&self) -> Result<Status, GitError> {
        let arguments = ["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all"];
        Ok(parse_status(&self.run(arguments)?))
    }

    pub fn stage(&self, paths: &[PathBuf]) -> Result<(), GitError> {
        self.run_on(&["add", "--all"], paths)
    }

    pub fn unstage(&self, paths: &[PathBuf], has_commits: bool) -> Result<(), GitError> {
        match has_commits {
            true => self.run_on(&["restore", "--staged"], paths),
            // Before the first commit there is nothing to restore from.
            false => self.run_on(&["rm", "--cached", "--quiet", "--force"], paths),
        }
    }

    /// Reverts the file to what is staged or committed. A new file is deleted.
    pub fn discard(&self, change: &Change) -> Result<(), GitError> {
        match change.kind {
            ChangeKind::Untracked => Ok(std::fs::remove_file(self.root.join(&change.path))?),
            _ => self.run_on(&["restore", "--worktree"], std::slice::from_ref(&change.path)),
        }
    }

    pub fn commit(&self, message: &str) -> Result<(), GitError> {
        let mut git = command(&self.root);
        git.args(["commit", "--file=-"]);
        with_input(git, message.as_bytes()).map(drop)
    }

    /// Redoes the last commit with this message and what is staged.
    pub fn amend(&self, message: &str) -> Result<(), GitError> {
        let mut git = command(&self.root);
        git.args(["commit", "--amend", "--allow-empty", "--file=-"]);
        with_input(git, message.as_bytes()).map(drop)
    }

    pub fn branches(&self) -> Result<Vec<Branch>, GitError> {
        let format = "--format=%(HEAD)%00%(refname)%00%(symref)";
        let output = self.run(["for-each-ref", format, "refs/heads", "refs/remotes"])?;
        Ok(parse_branches(&String::from_utf8_lossy(&output)))
    }

    pub fn switch(&self, name: &str) -> Result<(), GitError> {
        // `--guess` creates the local branch from one that only exists on the server.
        self.run(["switch", "--guess", "--end-of-options", name]).map(drop)
    }

    pub fn create_branch(&self, name: &str) -> Result<(), GitError> {
        self.run(["check-ref-format", "--branch", name])
            .map_err(|_| GitError::Failed(format!("“{name}” não serve como nome de branch.")))?;
        self.run(["switch", "--create", name]).map(drop)
    }

    pub fn fetch(&self) -> Result<(), GitError> {
        self.run_on_network(&["fetch", "--prune"])
    }

    pub fn pull(&self) -> Result<(), GitError> {
        // Divergence calls for a user decision, so here it is just an error.
        self.run_on_network(&["pull", "--ff-only"])
    }

    pub fn push(&self, has_upstream: bool) -> Result<(), GitError> {
        match has_upstream {
            true => self.run_on_network(&["push"]),
            false => self.run_on_network(&["push", "--set-upstream", "origin", "HEAD"]),
        }
    }

    /// Commands that may ask for a password. Without a terminal, the system `askpass` asks; if
    /// there is none, the command fails instead of waiting for an answer nobody sees.
    fn run_on_network(&self, arguments: &[&str]) -> Result<(), GitError> {
        let git = command(&self.root);
        let mut detached = Command::new("setsid");
        // A server that stops responding must not hold the panel forever.
        detached.args(["--wait", "timeout", "--kill-after=5", "600"]);
        detached.arg(git.get_program()).args(git.get_args()).args(arguments);
        detached.current_dir(&self.root).stdin(Stdio::null());
        for (name, value) in git.get_envs() {
            if let Some(value) = value {
                detached.env(name, value);
            }
        }
        match detached.output() {
            Ok(output) if output.status.code() == Some(124) => {
                Err(GitError::Failed("O servidor demorou demais para responder.".into()))
            }
            output => check(output).map(drop),
        }
    }

    /// Text of a file with conflicts, with Git's markers.
    pub fn read_conflict(&self, path: &Path) -> Result<String, GitError> {
        let file = self.root.join(path);
        // Following a link could lead to writing outside the repository.
        if !file.symlink_metadata()?.is_file() {
            let name = path.display();
            return Err(GitError::Failed(format!("{name} não é um arquivo comum.")));
        }
        String::from_utf8(std::fs::read(file)?).map_err(|_| {
            let name = path.display();
            let advice = "Resolva os conflitos no editor e marque como resolvido.";
            GitError::Failed(format!("{name} não está em UTF-8. {advice}"))
        })
    }

    /// Writes and stages the resolved file, if it is still what `read_conflict` returned.
    pub fn resolve(&self, path: &Path, original: &str, resolved: &str) -> Result<(), GitError> {
        if self.read_conflict(path)? != original {
            let name = path.display();
            return Err(GitError::Failed(format!(
                "{name} mudou depois de aberto. Confira os conflitos outra vez."
            )));
        }
        std::fs::write(self.root.join(path), resolved)?;
        self.stage(&[path.to_path_buf()])
    }

    pub fn log(&self, limit: usize) -> Result<Vec<Commit>, GitError> {
        let limit = format!("--max-count={limit}");
        let output = self.run(["log", &limit, "-z", "--format=%H%x1f%an%x1f%at%x1f%s"])?;
        Ok(parse_log(&String::from_utf8_lossy(&output)))
    }

    /// Changes in a file, in patch format.
    pub fn diff(&self, change: &Change, staged: bool) -> Result<String, GitError> {
        Ok(String::from_utf8_lossy(&self.diff_bytes(change, staged)?).into_owned())
    }

    fn diff_bytes(&self, change: &Change, staged: bool) -> Result<Vec<u8>, GitError> {
        if change.kind == ChangeKind::Untracked {
            let mut arguments = diff_arguments(&["diff", "--no-index"]);
            arguments.extend(["--".into(), "/dev/null".into(), change.path.clone().into()]);
            let output = command(&self.root).args(arguments).output().map_err(spawn_error)?;
            // With `--no-index`, exiting with 1 only means the files differ.
            return match output.status.code() {
                Some(0 | 1) => Ok(output.stdout),
                _ => Err(GitError::Failed(message(&output))),
            };
        }
        let mut arguments = diff_arguments(&["diff"]);
        if staged {
            arguments.push("--cached".into());
        }
        arguments.push("--".into());
        arguments.extend(change.original.clone().map(Into::into));
        arguments.push(change.path.clone().into());
        self.run(arguments)
    }

    /// The path of a file from the root of the repository.
    fn relative(&self, path: &Path) -> Option<PathBuf> {
        if let Ok(relative) = path.strip_prefix(&self.root) {
            return Some(relative.to_path_buf());
        }
        let canonical = path.canonicalize().ok()?;
        canonical.strip_prefix(&self.root).ok().map(Path::to_path_buf)
    }

    /// The file as it is in the last commit; `None` when Git does not track it.
    pub fn head_text(&self, path: &Path) -> Result<Option<String>, GitError> {
        self.text_at("HEAD", path)
    }

    /// The file as it is staged, or as in the last commit when it is not.
    pub fn index_text(&self, path: &Path) -> Result<Option<String>, GitError> {
        self.text_at("", path)
    }

    fn text_at(&self, version: &str, path: &Path) -> Result<Option<String>, GitError> {
        let Some(relative) = self.relative(path) else { return Ok(None) };
        let spec = format!("{version}:{}", relative.to_string_lossy());
        let output = command(&self.root).args(["show", "--end-of-options", &spec]).output();
        match output {
            Ok(output) if output.status.success() => {
                Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()))
            }
            Ok(_) => Ok(None),
            Err(error) => Err(spawn_error(error)),
        }
    }

    /// Changes whenever something is staged or unstaged.
    pub fn index_state(&self) -> Result<String, GitError> {
        let output = self.run(["rev-parse", "--git-path", "index"])?;
        let path = output.strip_suffix(b"\n").unwrap_or(&output);
        // Before the first `git add` there is no index.
        let file = std::fs::metadata(self.root.join(OsStr::from_bytes(path))).ok();
        Ok(file
            .map_or_else(String::new, |file| format!("{:?} {}", file.modified().ok(), file.len())))
    }

    /// The whole message of the last commit.
    pub fn last_message(&self) -> Result<String, GitError> {
        let output = self.run(["log", "--max-count=1", "--format=%B"])?;
        Ok(String::from_utf8_lossy(&output).trim().to_owned())
    }

    /// Changes a commit introduced.
    pub fn commit_diff(&self, hash: &str) -> Result<String, GitError> {
        let mut arguments = diff_arguments(&["show", "--format=", "--diff-merges=first-parent"]);
        arguments.extend(["--end-of-options".into(), hash.into()]);
        Ok(String::from_utf8_lossy(&self.run(arguments)?).into_owned())
    }
}

/// Differences between what is on disk and what is being edited, in patch format.
pub fn compare(path: &Path, disk: &str, edited: &str) -> Result<String, GitError> {
    let dir = tempfile::tempdir()?;
    let name = path.file_name().unwrap_or(OsStr::new("arquivo"));
    let mut files = [PathBuf::from("disco"), PathBuf::from("edicao")];
    for (file, text) in files.iter_mut().zip([disk, edited]) {
        std::fs::create_dir(dir.path().join(&*file))?;
        file.push(name);
        std::fs::write(dir.path().join(&*file), text)?;
    }
    let mut arguments = diff_arguments(&["diff", "--no-index"]);
    arguments.push("--".into());
    arguments.extend(files.map(OsString::from));
    let output = command(dir.path()).args(arguments).output().map_err(spawn_error)?;
    match output.status.code() {
        Some(0 | 1) => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        _ => Err(GitError::Failed(message(&output))),
    }
}

fn command(folder: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(folder)
        // A downloaded repository must not be able to pick a program to run just by being opened.
        .args(["-c", "core.fsmonitor=false"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_LITERAL_PATHSPECS", "1")
        // Without this, a commit would open the terminal text editor in some cases.
        .env("GIT_EDITOR", "true")
        .stdin(Stdio::null());
    command
}

/// Options that make the patch the same for any user configuration.
fn diff_arguments(start: &[&str]) -> Vec<OsString> {
    let fixed = [
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--find-renames",
        // The whole file: whoever displays it decides what to collapse.
        "--unified=100000",
    ];
    start.iter().chain(&fixed).map(OsString::from).collect()
}

fn with_input(mut git: Command, input: &[u8]) -> Result<Vec<u8>, GitError> {
    let child = git.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let mut child = child.map_err(spawn_error)?;
    if let Some(mut stdin) = child.stdin.take()
        && let Err(error) = stdin.write_all(input)
        // If Git gave up before reading everything, the reason is in its output.
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        return Err(error.into());
    }
    check(child.wait_with_output())
}

fn spawn_error(error: io::Error) -> GitError {
    match error.kind() {
        io::ErrorKind::NotFound => GitError::NotFound,
        _ => GitError::Io(error),
    }
}

fn check(output: io::Result<Output>) -> Result<Vec<u8>, GitError> {
    let output = output.map_err(spawn_error)?;
    match output.status.success() {
        true => Ok(output.stdout),
        false => Err(GitError::Failed(message(&output))),
    }
}

fn message(output: &Output) -> String {
    // Some errors, like "nothing to commit", go to standard output.
    let text = if output.stderr.is_empty() { &output.stdout } else { &output.stderr };
    String::from_utf8_lossy(text).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn repository() -> (tempfile::TempDir, Repository) {
        let dir = tempfile::tempdir().unwrap();
        let repository = Repository::create(dir.path()).unwrap();
        for (name, value) in
            [("user.name", "Ana"), ("user.email", "ana@example.com"), ("commit.gpgsign", "false")]
        {
            repository.run(["config", name, value]).unwrap();
        }
        repository.run(["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();
        (dir, repository)
    }

    #[test]
    fn reads_the_committed_version_of_a_file() {
        let (dir, repository) = repository();
        let file = dir.path().join("Pedido.cs");
        fs::write(&file, "um\n").unwrap();
        assert_eq!(repository.head_text(&file).unwrap(), None);
        repository.stage(&["Pedido.cs".into()]).unwrap();
        repository.commit("Primeiro").unwrap();
        fs::write(&file, "dois\n").unwrap();
        assert_eq!(repository.head_text(&file).unwrap().as_deref(), Some("um\n"));
        assert_eq!(repository.head_text(&dir.path().join("Novo.cs")).unwrap(), None);
    }

    fn names(changes: &[Change]) -> Vec<(&str, ChangeKind)> {
        changes.iter().map(|change| (change.path.to_str().unwrap(), change.kind)).collect()
    }

    #[test]
    fn stages_commits_and_tells_what_changed() {
        let (dir, repository) = repository();
        let file = dir.path().join("olá mundo.cs");
        fs::write(&file, "um\n").unwrap();
        let status = repository.status().unwrap();
        assert!(!status.has_commits);
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(names(&status.changes), [("olá mundo.cs", ChangeKind::Untracked)]);
        assert!(repository.diff(&status.changes[0], false).unwrap().contains("+um"));

        let paths = ["olá mundo.cs".into()];
        repository.stage(&paths).unwrap();
        repository.unstage(&paths, false).unwrap();
        assert!(repository.status().unwrap().staged.is_empty());
        repository.stage(&paths).unwrap();
        repository.commit("Primeiro: \"aspas\"\n\nCorpo").unwrap();
        let log = repository.log(10).unwrap();
        assert_eq!(
            (log[0].subject.as_str(), log[0].author.as_str()),
            ("Primeiro: \"aspas\"", "Ana")
        );
        assert!(repository.commit_diff(&log[0].hash).unwrap().contains("+um"));

        fs::write(&file, "dois\n").unwrap();
        repository.stage(&paths).unwrap();
        fs::write(&file, "três\n").unwrap();
        let status = repository.status().unwrap();
        assert_eq!(names(&status.staged), [("olá mundo.cs", ChangeKind::Modified)]);
        assert_eq!(names(&status.changes), [("olá mundo.cs", ChangeKind::Modified)]);
        assert!(repository.diff(&status.staged[0], true).unwrap().contains("+dois"));

        repository.discard(&status.changes[0]).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "dois\n");
        repository.unstage(&paths, true).unwrap();
        assert_eq!(
            names(&repository.status().unwrap().changes),
            [("olá mundo.cs", ChangeKind::Modified)]
        );
    }

    #[test]
    fn renames_keep_the_old_name() {
        let (dir, repository) = repository();
        fs::write(dir.path().join("a.cs"), "linha\n".repeat(20)).unwrap();
        repository.stage(&["a.cs".into()]).unwrap();
        repository.commit("a").unwrap();
        repository.run(["mv", "a.cs", "b c.cs"]).unwrap();
        let status = repository.status().unwrap();
        assert_eq!(names(&status.staged), [("b c.cs", ChangeKind::Renamed)]);
        assert_eq!(status.staged[0].original.as_deref(), Some(Path::new("a.cs")));
        assert!(repository.diff(&status.staged[0], true).unwrap().contains("rename from a.cs"));
    }

    #[test]
    fn branches_diverge_conflict_and_travel_to_a_server() {
        let (dir, repository) = repository();
        let file = dir.path().join("a.cs");
        let paths = ["a.cs".into()];
        let commit = |text: &str| {
            fs::write(&file, text).unwrap();
            repository.stage(&paths).unwrap();
            repository.commit(text).unwrap();
        };
        commit("base\n");
        repository.create_branch("feature/x").unwrap();
        commit("deles\n");
        repository.switch("main").unwrap();
        commit("nosso\n");
        let branches = repository.branches().unwrap();
        let current: Vec<_> = branches.iter().filter(|branch| branch.is_current).collect();
        assert_eq!((branches.len(), current[0].name.as_str()), (2, "main"));
        assert!(repository.create_branch("a..b").is_err());
        assert!(repository.switch("--detach").is_err());

        repository.run(["merge", "feature/x"]).unwrap_err();
        let status = repository.status().unwrap();
        assert_eq!(names(&status.conflicts), [("a.cs", ChangeKind::Conflicted)]);
        let conflict = repository.read_conflict(Path::new("a.cs")).unwrap();
        assert!(conflict.contains("<<<<<<<"));
        assert!(repository.resolve(Path::new("a.cs"), "outro", "junto\n").is_err());
        repository.resolve(Path::new("a.cs"), &conflict, "junto\n").unwrap();
        repository.commit("junto").unwrap();
        assert!(repository.status().unwrap().conflicts.is_empty());

        let server = tempfile::tempdir().unwrap();
        check(command(server.path()).args(["init", "--bare"]).output()).unwrap();
        let url = server.path().to_str().unwrap();
        repository.run(["remote", "add", "origin", url]).unwrap();
        repository.push(false).unwrap();
        commit("depois\n");
        let status = repository.status().unwrap();
        assert_eq!((status.upstream.as_deref(), status.ahead), (Some("origin/main"), 1));
        repository.push(true).unwrap();
        repository.fetch().unwrap();
        repository.pull().unwrap();
        assert_eq!(repository.status().unwrap().ahead, 0);
        // The server's branch with the same name does not appear twice.
        assert_eq!(repository.branches().unwrap().len(), 2);
    }

    #[test]
    fn compares_the_disk_with_the_edited_text() {
        let patch = compare(Path::new("/x/Olá mundo.cs"), "um\ndois\n", "um\ntrês\n").unwrap();
        assert!(patch.contains("-dois") && patch.contains("+três"), "{patch}");
    }

    #[test]
    fn folder_without_repository_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Repository::find(dir.path()).unwrap(), None);
    }

    #[test]
    fn the_last_commit_can_be_redone() {
        let sandbox = testing::Sandbox::new();
        let git = &sandbox.repository;
        sandbox.commit("a.cs", "um\n", "Início");
        sandbox.commit("a.cs", "dois\n", "Dois\n\nCorpo");
        assert_eq!(git.last_message().unwrap(), "Dois\n\nCorpo");
        let before = git.index_state().unwrap();
        sandbox.write("a.cs", "dois e meio\n");
        git.stage(&["a.cs".into()]).unwrap();
        assert_ne!(git.index_state().unwrap(), before);
        let file = sandbox.path().join("a.cs");
        assert_eq!(git.index_text(&file).unwrap().as_deref(), Some("dois e meio\n"));
        assert_eq!(git.head_text(&file).unwrap().as_deref(), Some("dois\n"));
        git.amend("Dois e meio").unwrap();
        let subjects: Vec<_> = git.log(10).unwrap().into_iter().map(|it| it.subject).collect();
        assert_eq!(subjects, ["Dois e meio", "Início"]);
        assert_eq!(git.head_text(&file).unwrap().as_deref(), Some("dois e meio\n"));
    }
}
