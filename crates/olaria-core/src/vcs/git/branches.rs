//! Creating, switching, joining and deleting branches.

use std::path::PathBuf;

use super::{GitError, Network, OperationKind, Repository, StashScope, check, command};

/// What to check out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checkout {
    Branch(String),
    /// A branch of a server: creates the local one that follows it, unless there is one already.
    Remote {
        remote: String,
        name: String,
    },
    /// A tag or a commit, outside any branch.
    Detached(String),
}

impl Checkout {
    /// Where the changes of a pull request are, after [`Repository::fetch_pull`].
    pub fn of_pull(remote: &str, number: u64, branch: Option<&str>) -> Self {
        match branch {
            Some(name) => Self::Remote { remote: remote.to_owned(), name: name.to_owned() },
            None => Self::Branch(format!("pr/{number}")),
        }
    }

    /// The name to show.
    pub fn name(&self) -> &str {
        match self {
            Self::Branch(name) | Self::Remote { name, .. } | Self::Detached(name) => name,
        }
    }
}

/// What to do with changes that are in the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InTheWay {
    /// Fails with [`GitError::WouldOverwrite`].
    Keep,
    Stash,
    /// All the changes are lost, including the ones that are not in the way.
    Discard,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewBranch {
    pub name: String,
    /// The branch, tag or commit where it starts.
    pub base: String,
    pub checkout: bool,
}

/// Why Git would not take this name for a branch: the rules of `git check-ref-format`.
pub fn check_branch_name(name: &str) -> Result<(), &'static str> {
    const FORBIDDEN: [char; 8] = [' ', '~', '^', ':', '?', '*', '[', '\\'];
    match () {
        () if name.is_empty() => Err("Informe o nome da branch."),
        () if name.contains(' ') => Err("O nome não pode ter espaços."),
        () if name.contains("..") => Err("“..” não pode aparecer no nome."),
        () if name.contains(|it: char| FORBIDDEN.contains(&it) || it.is_control()) => {
            Err("O nome não pode ter ~ ^ : ? * [ nem \\.")
        }
        () if name.starts_with('-') => Err("O nome não pode começar com “-”."),
        () if name.split('/').any(str::is_empty) => {
            Err("O nome não pode começar nem terminar com “/”, nem ter “//”.")
        }
        () if name.split('/').any(|part| part.starts_with('.') || part.ends_with(".lock")) => {
            Err("Nenhuma parte do nome pode começar com “.” nem terminar com “.lock”.")
        }
        () if name.ends_with('.') => Err("O nome não pode terminar com “.”."),
        () if name.contains("@{") || name == "@" || name == "HEAD" => {
            Err("Este nome é reservado pelo Git.")
        }
        () => Ok(()),
    }
}

/// The files Git lists when a checkout would write over them.
fn overwritten(text: &str) -> Vec<PathBuf> {
    if !text.contains("would be overwritten by") {
        return Vec::new();
    }
    let names = text.lines().filter_map(|line| line.strip_prefix('\t'));
    names.map(|name| PathBuf::from(name.trim())).collect()
}

impl Repository {
    /// For commands whose messages are recognized.
    fn run_in_english(&self, arguments: &[&str]) -> Result<(), GitError> {
        check(command(&self.root).env("LC_ALL", "C").args(arguments).output()).map(drop)
    }

    fn has_branch(&self, name: &str) -> bool {
        let reference = format!("refs/heads/{name}");
        self.run(["show-ref", "--verify", "--quiet", &reference]).is_ok()
    }

    pub fn checkout(&self, target: &Checkout, in_the_way: InTheWay) -> Result<(), GitError> {
        if in_the_way == InTheWay::Stash {
            let message = format!("Antes de ir para {}", target.name());
            self.stash(&message, StashScope::Untracked)?;
        }
        let mut arguments = vec!["switch"];
        if in_the_way == InTheWay::Discard {
            // Also over new files, which `--discard-changes` alone respects.
            arguments.push("--force");
        }
        let followed;
        match target {
            Checkout::Remote { remote, name } if !self.has_branch(name) => {
                followed = format!("{remote}/{name}");
                arguments.extend(["--create", name, "--track", &followed]);
            }
            Checkout::Branch(name) | Checkout::Remote { name, .. } => {
                arguments.extend(["--no-guess", "--end-of-options", name]);
            }
            Checkout::Detached(name) => {
                arguments.extend(["--detach", "--end-of-options", name]);
            }
        }
        self.run_in_english(&arguments).map_err(|error| match error {
            GitError::Failed(text) => match overwritten(&text) {
                files if files.is_empty() => GitError::Failed(text),
                files => GitError::WouldOverwrite(files),
            },
            error => error,
        })
    }

    pub fn create_branch(&self, new: &NewBranch) -> Result<(), GitError> {
        let NewBranch { name, base, checkout } = new;
        check_branch_name(name).map_err(|error| GitError::Failed(error.into()))?;
        if self.has_branch(name) {
            return Err(GitError::Failed(format!("Já existe uma branch chamada {name}.")));
        }
        let base = if base.is_empty() { "HEAD" } else { base };
        // `--no-track`: starting from a branch of the server does not mean sending to it.
        if self.head()?.is_none() {
            // Before the first commit, a branch is only a name.
            return self.run(["switch", "--orphan", name]).map(drop);
        }
        self.run(["branch", "--no-track", "--end-of-options", name, base])?;
        if *checkout {
            self.checkout(&Checkout::Branch(name.clone()), InTheWay::Keep)?;
        }
        Ok(())
    }

    pub fn rename_branch(&self, name: &str, new: &str) -> Result<(), GitError> {
        check_branch_name(new).map_err(|error| GitError::Failed(error.into()))?;
        self.run(["branch", "--move", "--end-of-options", name, new]).map(drop)
    }

    /// Without `force`, a branch with commits that are nowhere else fails with
    /// [`GitError::NotMerged`].
    pub fn delete_branch(&self, name: &str, force: bool) -> Result<(), GitError> {
        let how = if force { "-D" } else { "-d" };
        self.run_in_english(&["branch", how, "--end-of-options", name]).map_err(|error| match error
        {
            GitError::Failed(text) if text.contains("not fully merged") => {
                GitError::NotMerged(name.to_owned())
            }
            error => error,
        })
    }

    pub fn delete_remote_branch(
        &self,
        network: &Network,
        remote: &str,
        name: &str,
    ) -> Result<(), GitError> {
        let reference = format!("refs/heads/{name}");
        self.on_network(network, &["push", "--progress", "--delete", remote, &reference])
    }

    /// Brings the branch of a pull request and says what to check out. `branch` is `None` when it is
    /// in someone else's repository: GitHub keeps a copy, which here becomes `pr/12`.
    pub fn fetch_pull(
        &self,
        network: &Network,
        remote: &str,
        number: u64,
        branch: Option<&str>,
    ) -> Result<Checkout, GitError> {
        let fetch = |what: &str| self.on_network(network, &["fetch", "--progress", remote, what]);
        let target = Checkout::of_pull(remote, number, branch);
        if let Checkout::Remote { name, .. } = &target {
            fetch(&format!("+refs/heads/{name}:refs/remotes/{remote}/{name}"))?;
            return Ok(target);
        }
        let copy = format!("refs/pull/{number}/head");
        if self.status()?.branch.as_deref() == Some(target.name()) {
            // Git does not write over the branch that is checked out.
            fetch(&copy)?;
            self.run(["merge", "--ff-only", "FETCH_HEAD"])?;
        } else {
            fetch(&format!("{copy}:refs/heads/{}", target.name()))?;
        }
        Ok(target)
    }

    /// The branch new ones start from on a server, when it is known here.
    pub fn main_branch(&self, remote: &str) -> Option<String> {
        let head = format!("refs/remotes/{remote}/HEAD");
        let found = self.run(["symbolic-ref", "--quiet", &head]).ok()?;
        let prefix = format!("refs/remotes/{remote}/");
        Some(String::from_utf8_lossy(&found).trim().strip_prefix(&prefix)?.to_owned())
    }

    /// The branch of the server, as in `origin/main`, that a local one follows.
    pub fn set_upstream(&self, name: &str, upstream: Option<&str>) -> Result<(), GitError> {
        let upstream = match upstream {
            Some(upstream) => format!("--set-upstream-to={upstream}"),
            None => "--unset-upstream".into(),
        };
        self.run(["branch", &upstream, "--end-of-options", name]).map(drop)
    }

    /// Joins this branch, tag or commit into what is checked out. Stopping at conflicts is not a
    /// failure: [`super::Status::operation`] tells it.
    pub fn merge(&self, reference: &str) -> Result<(), GitError> {
        self.start(&["merge", "--no-edit", "--end-of-options", reference])
    }

    /// Puts the commits of the current branch on top of this one.
    pub fn rebase(&self, onto: &str) -> Result<(), GitError> {
        self.start(&["rebase", "--autostash", "--end-of-options", onto])
    }

    /// Runs a command that may stop at conflicts, to be continued later.
    pub(super) fn start(&self, arguments: &[&str]) -> Result<(), GitError> {
        let result = self.run_in_english(arguments);
        if let Err(GitError::Failed(text)) = &result {
            let status = self.status()?;
            let kind = status.operation.as_ref().map(|it| it.kind);
            if kind.is_some() && !status.conflicts.is_empty() {
                return Ok(());
            }
            // Git also stops when what a commit did is already there.
            if status.staged.is_empty()
                && let Some(kind @ (OperationKind::CherryPick | OperationKind::Revert)) = kind
            {
                return self.start(&[kind.command(), "--skip"]);
            }
            let files = overwritten(text);
            if files.is_empty() && text.contains("would be overwritten by") {
                let error = "Confirme ou guarde antes as alterações preparadas.";
                return Err(GitError::Failed(error.into()));
            }
            if !files.is_empty() {
                let files: Vec<_> = files.iter().map(|it| it.display().to_string()).collect();
                return Err(GitError::Failed(format!(
                    "Confirme ou guarde antes as alterações em {}.",
                    files.join(", ")
                )));
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{OperationKind, testing::Sandbox},
        *,
    };

    fn branch(name: &str) -> Checkout {
        Checkout::Branch(name.into())
    }

    fn new(name: &str, base: &str, checkout: bool) -> NewBranch {
        NewBranch { name: name.into(), base: base.into(), checkout }
    }

    #[test]
    fn names_follow_the_rules_of_git() {
        let sandbox = Sandbox::new();
        for name in [
            "main",
            "feature/x",
            "a.b",
            "é",
            "x@y",
            "a..b",
            "a b",
            "/a",
            "a/",
            "a//b",
            ".a",
            "a/.b",
            "a.lock",
            "a.",
            "a@{b",
            "-a",
            "a~",
            "a^",
            "a:",
            "a?",
            "a*",
            "a[",
            "a\\",
            "a\tb",
        ] {
            let accepted = sandbox.repository.run(["check-ref-format", "--branch", name]).is_ok();
            assert_eq!(check_branch_name(name).is_ok(), accepted, "{name:?}");
        }
        assert!(check_branch_name("").is_err());
        assert!(check_branch_name("HEAD").is_err() && check_branch_name("@").is_err());
    }

    #[test]
    fn branches_start_anywhere_and_take_changes_along() {
        let sandbox = Sandbox::new();
        let git = &sandbox.repository;
        sandbox.commit("a.cs", "um\n", "Início");
        git.create_branch(&new("velha", "", false)).unwrap();
        sandbox.commit("a.cs", "dois\n", "Dois");
        sandbox.commit("b.cs", "um\n", "B");
        assert_eq!(git.status().unwrap().branch.as_deref(), Some("main"));
        assert!(git.create_branch(&new("velha", "", false)).is_err());

        // `novo.cs` is in nobody's way; `a.cs` is different on the other side.
        sandbox.write("novo.cs", "novo\n");
        git.checkout(&branch("velha"), InTheWay::Keep).unwrap();
        assert_eq!(git.status().unwrap().changes.len(), 1);
        git.create_branch(&new("feature/x", "main", true)).unwrap();
        assert_eq!(git.status().unwrap().branch.as_deref(), Some("feature/x"));

        sandbox.write("a.cs", "três\n");
        let refused = git.checkout(&branch("velha"), InTheWay::Keep).unwrap_err();
        assert!(
            matches!(refused, GitError::WouldOverwrite(files) if files == [PathBuf::from("a.cs")])
        );
        git.checkout(&branch("velha"), InTheWay::Stash).unwrap();
        assert!(git.status().unwrap().changes.is_empty());
        assert_eq!(git.stashes().unwrap()[0].message, "Antes de ir para velha");

        // A new file that exists on the other side.
        sandbox.write("b.cs", "outro\n");
        let refused = git.checkout(&branch("main"), InTheWay::Keep).unwrap_err();
        assert!(
            matches!(refused, GitError::WouldOverwrite(files) if files == [PathBuf::from("b.cs")])
        );
        git.checkout(&branch("main"), InTheWay::Discard).unwrap();
        assert!(git.status().unwrap().changes.is_empty());

        git.checkout(&Checkout::Detached("velha".into()), InTheWay::Keep).unwrap();
        assert_eq!(git.status().unwrap().branch, None);
        assert!(git.checkout(&branch("--detach"), InTheWay::Keep).is_err());
    }

    #[test]
    fn branches_are_renamed_and_deleted() {
        let sandbox = Sandbox::new();
        let git = &sandbox.repository;
        sandbox.commit("a.cs", "um\n", "Início");
        git.create_branch(&new("x", "", true)).unwrap();
        sandbox.commit("a.cs", "dois\n", "Só aqui");
        git.rename_branch("x", "y").unwrap();
        assert!(git.rename_branch("y", "a..b").is_err());
        git.checkout(&branch("main"), InTheWay::Keep).unwrap();
        assert!(
            matches!(git.delete_branch("y", false), Err(GitError::NotMerged(name)) if name == "y")
        );
        git.delete_branch("y", true).unwrap();
        assert!(!git.has_branch("y"));
    }

    #[test]
    fn a_branch_of_the_server_is_followed() {
        let sandbox = Sandbox::new();
        let git = &sandbox.repository;
        sandbox.commit("a.cs", "um\n", "Início");
        let _server = sandbox.with_server();
        sandbox.git(&["push", "-q", "origin", "main:frete"]);
        let remote = Checkout::Remote { remote: "origin".into(), name: "frete".into() };
        git.checkout(&remote, InTheWay::Keep).unwrap();
        let upstream = || git.status().unwrap().upstream;
        assert_eq!(upstream().as_deref(), Some("origin/frete"));
        git.checkout(&branch("main"), InTheWay::Keep).unwrap();
        git.checkout(&remote, InTheWay::Keep).unwrap();
        git.set_upstream("frete", None).unwrap();
        assert_eq!(upstream(), None);
        git.set_upstream("frete", Some("origin/main")).unwrap();
        assert_eq!(upstream().as_deref(), Some("origin/main"));
        git.delete_remote_branch(&Network::silent(), "origin", "frete").unwrap();
        assert!(git.references().unwrap().remote.iter().all(|it| it.name != "frete"));
    }

    /// `x` and `main` changed the same line of `a.cs`; `y` only added a file.
    fn diverged() -> Sandbox {
        let sandbox = Sandbox::new();
        let git = &sandbox.repository;
        sandbox.commit("a.cs", "um\n", "Início");
        git.create_branch(&new("y", "", true)).unwrap();
        sandbox.commit("y.cs", "y\n", "Y");
        git.create_branch(&new("x", "main", true)).unwrap();
        sandbox.commit("x.cs", "x\n", "X");
        sandbox.commit("a.cs", "deles\n", "Deles");
        git.checkout(&branch("main"), InTheWay::Keep).unwrap();
        sandbox.commit("a.cs", "nosso\n", "Nosso");
        sandbox
    }

    fn resolve(sandbox: &Sandbox, text: &str) {
        sandbox.write("a.cs", text);
        sandbox.repository.stage(&["a.cs".into()]).unwrap();
    }

    #[test]
    fn merges_stop_at_conflicts_and_go_on() {
        let sandbox = diverged();
        let git = &sandbox.repository;
        git.merge("y").unwrap();
        assert_eq!(git.status().unwrap().operation, None);
        assert!(git.log(1).unwrap()[0].subject.starts_with("Merge branch 'y'"));

        git.merge("x").unwrap();
        let status = git.status().unwrap();
        let operation = status.operation.clone().unwrap();
        assert_eq!((operation.kind, status.conflicts.len()), (OperationKind::Merge, 1));
        assert_eq!(operation.message.as_deref(), Some("Merge branch 'x'"));
        assert!(git.continue_operation(&operation, None).is_err());
        git.abort_operation(&operation).unwrap();
        assert_eq!(git.status().unwrap().operation, None);

        git.merge("x").unwrap();
        resolve(&sandbox, "junto\n");
        git.continue_operation(&operation, Some("Junta x")).unwrap();
        assert_eq!(git.log(1).unwrap()[0].subject, "Junta x");
        assert!(git.merge("nada").is_err());
    }

    #[test]
    fn rebases_stop_at_each_conflict() {
        let sandbox = diverged();
        let git = &sandbox.repository;
        git.checkout(&branch("x"), InTheWay::Keep).unwrap();
        git.rebase("main").unwrap();
        let status = git.status().unwrap();
        let operation = status.operation.unwrap();
        let kind = OperationKind::Rebase { step: 2, total: 2 };
        assert_eq!((operation.kind, operation.branch.as_deref()), (kind, Some("x")));
        git.abort_operation(&operation).unwrap();
        assert_eq!(git.status().unwrap().branch.as_deref(), Some("x"));

        git.rebase("main").unwrap();
        resolve(&sandbox, "junto\n");
        git.continue_operation(&operation, None).unwrap();
        let subjects: Vec<_> = git.log(9).unwrap().into_iter().map(|it| it.subject).collect();
        assert_eq!(subjects, ["Deles", "X", "Nosso", "Início"]);

        sandbox.git(&["reset", "-q", "--hard", "ORIG_HEAD"]);
        git.rebase("main").unwrap();
        git.skip_step(&operation).unwrap();
        let status = git.status().unwrap();
        assert_eq!((status.operation, status.branch.as_deref()), (None, Some("x")));
        assert_eq!(git.log(1).unwrap()[0].subject, "X");
    }

    #[test]
    fn the_branch_of_a_pull_request_comes_from_the_server() {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "um\n", "Um");
        let server = sandbox.with_server();
        let git = &sandbox.repository;
        sandbox.git(&["switch", "-qc", "frete"]);
        sandbox.commit("a.cs", "dois\n", "Dois");
        sandbox.git(&["push", "-q", "origin", "frete", "frete:refs/pull/7/head"]);
        sandbox.git(&["switch", "-q", "main"]);
        sandbox.git(&["branch", "-qD", "frete"]);
        let network = Network::silent();
        assert_eq!(git.main_branch("origin"), None);
        sandbox.git(&["remote", "set-head", "origin", "main"]);
        assert_eq!(git.main_branch("origin").as_deref(), Some("main"));
        let target = git.fetch_pull(&network, "origin", 6, Some("frete")).unwrap();
        git.checkout(&target, InTheWay::Keep).unwrap();
        assert_eq!(git.status().unwrap().upstream.as_deref(), Some("origin/frete"));

        let target = git.fetch_pull(&network, "origin", 7, None).unwrap();
        assert_eq!(target, branch("pr/7"));
        git.checkout(&target, InTheWay::Keep).unwrap();
        // Someone sends one more commit, and this branch is already checked out.
        let folder = server.path().to_str().unwrap();
        let next = sandbox.git(&["commit-tree", "-p", "HEAD", "-m", "Três", "HEAD^{tree}"]);
        sandbox.git(&["push", "-q", folder, &format!("{}:refs/pull/7/head", next.trim())]);
        git.fetch_pull(&network, "origin", 7, None).unwrap();
        assert_eq!(git.head().unwrap().as_deref(), Some(next.trim()));
    }
}
