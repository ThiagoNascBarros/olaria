//! Fixing the history (OLARIA-062): bringing commits from elsewhere, undoing them, going back to
//! one, and tags.

use super::{GitError, Network, Repository, check_branch_name, command, with_input};

/// What happens to the changes when the branch goes back to another commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetMode {
    /// The files stay as they are: what the commits did becomes changes to commit.
    Mixed,
    /// The files go back too, and what was not committed is lost.
    Hard,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTag {
    pub name: String,
    /// With one, the tag keeps who created it and when.
    pub message: String,
    /// The commit.
    pub target: String,
}

/// For a merge, what it brought to the branch it was made on. Other commits have a single parent.
const FIRST_PARENT: &str = "--mainline=1";

/// How Git says that a commit would be empty.
const NOTHING: [&str; 3] = ["nothing to commit", "nothing added to commit", "no changes added"];

impl Repository {
    fn commit_at(&self, reference: &str) -> Result<String, GitError> {
        let reference = format!("{reference}^{{commit}}");
        let hash = self.run(["rev-parse", "--verify", "--quiet", "--end-of-options", &reference]);
        Ok(String::from_utf8_lossy(&hash?).trim().to_owned())
    }

    /// Repeats these commits, the oldest first, on what is checked out. Stopping at conflicts is
    /// not a failure: [`super::Status::operation`] tells it.
    pub fn cherry_pick(&self, commits: &[String]) -> Result<(), GitError> {
        let before = self.head()?;
        let mut arguments = vec!["cherry-pick", FIRST_PARENT, "--end-of-options"];
        arguments.extend(commits.iter().map(String::as_str));
        self.start(&arguments)?;
        self.require_progress(before, "O que estes commits fazem já está na branch atual.")
    }

    /// Commits the opposite of what this one did.
    pub fn revert(&self, commit: &str) -> Result<(), GitError> {
        let before = self.head()?;
        match self.start(&["revert", "--no-edit", FIRST_PARENT, "--end-of-options", commit]) {
            // Unlike a cherry-pick, it does not stop: there was nothing to undo.
            Err(GitError::Failed(text)) if NOTHING.iter().any(|it| text.contains(it)) => {}
            result => result?,
        }
        self.require_progress(before, "O que este commit fez já foi desfeito.")
    }

    /// Fails with `reason` when there was nothing to do.
    fn require_progress(&self, before: Option<String>, reason: &str) -> Result<(), GitError> {
        match self.head()? == before && self.operation()?.is_none() {
            true => Err(GitError::Failed(reason.into())),
            false => Ok(()),
        }
    }

    /// Takes the current branch to this commit.
    pub fn reset(&self, commit: &str, mode: ResetMode) -> Result<(), GitError> {
        let mode = match mode {
            ResetMode::Mixed => "--mixed",
            ResetMode::Hard => "--hard",
        };
        self.run(["reset", "--quiet", mode, commit, "--"]).map(drop)
    }

    /// Goes back to where the branch was before the last [`Self::reset`], which went to `commit`.
    /// What was changed since then stays.
    pub fn undo_reset(&self, commit: &str, mode: ResetMode) -> Result<(), GitError> {
        if self.head()?.as_deref() != Some(commit) {
            return Err(GitError::Failed(
                "O repositório mudou depois da redefinição, que não pode mais ser desfeita.".into(),
            ));
        }
        let mode = match mode {
            ResetMode::Mixed => "--mixed",
            // Like `--hard`, but refuses to write over a file that was changed.
            ResetMode::Hard => "--keep",
        };
        self.run(["reset", "--quiet", mode, "ORIG_HEAD"]).map(drop)
    }

    pub fn create_tag(&self, tag: &NewTag) -> Result<(), GitError> {
        let NewTag { name, message, target } = tag;
        check_branch_name(name).map_err(|error| GitError::Failed(error.into()))?;
        if self.commit_at(&format!("refs/tags/{name}")).is_ok() {
            return Err(GitError::Failed(format!("Já existe uma marca chamada {name}.")));
        }
        if message.trim().is_empty() {
            // Signing, if configured, needs a message.
            let arguments = ["tag", "--no-sign", "--end-of-options", name, target];
            return self.run(arguments).map(drop);
        }
        let mut git = command(&self.root);
        // A line that starts with `#` is part of the message.
        git.args(["tag", "--annotate", "--file=-", "--cleanup=whitespace", "--end-of-options"]);
        git.args([name, target]);
        with_input(git, message.trim().as_bytes()).map(drop)
    }

    pub fn delete_tag(&self, name: &str) -> Result<(), GitError> {
        self.run(["tag", "--delete", "--end-of-options", name]).map(drop)
    }

    pub fn push_tag(&self, network: &Network, remote: &str, name: &str) -> Result<(), GitError> {
        let reference = format!("refs/tags/{name}");
        self.on_network(network, &["push", "--progress", remote, &reference])
    }

    pub fn delete_remote_tag(
        &self,
        network: &Network,
        remote: &str,
        name: &str,
    ) -> Result<(), GitError> {
        let reference = format!("refs/tags/{name}");
        self.on_network(network, &["push", "--progress", "--delete", remote, &reference])
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{
        super::{OperationKind, testing::Sandbox},
        *,
    };

    impl Sandbox {
        fn hash(&self, reference: &str) -> String {
            self.repository.commit_at(reference).unwrap()
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.path().join(name)).unwrap()
        }

        fn subjects(&self) -> Vec<String> {
            self.git(&["log", "--format=%s"]).lines().map(str::to_owned).collect()
        }
    }

    /// `main` and `outra` changed the same line; `outra` has two more files.
    fn diverged() -> Sandbox {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "um\n", "Um");
        sandbox.git(&["switch", "-qc", "outra"]);
        sandbox.commit("b.cs", "b\n", "B");
        sandbox.commit("a.cs", "outra\n", "Conflito");
        sandbox.commit("c.cs", "c\n", "C");
        sandbox.git(&["switch", "-q", "main"]);
        sandbox.commit("a.cs", "main\n", "Dois");
        sandbox
    }

    #[test]
    fn picks_commits_in_order_and_stops_at_conflicts() {
        let sandbox = diverged();
        let git = &sandbox.repository;
        let hashes = ["outra~2", "outra~1", "outra"].map(|it| sandbox.hash(it));
        git.cherry_pick(&hashes[..1]).unwrap();
        assert_eq!(sandbox.subjects(), ["B", "Dois", "Um"]);
        // The first one is already there and is skipped; the second one collides.
        git.cherry_pick(&hashes).unwrap();
        let status = git.status().unwrap();
        let operation = status.operation.unwrap();
        assert_eq!(operation.kind, OperationKind::CherryPick);
        assert_eq!(status.conflicts.len(), 1);
        sandbox.write("a.cs", "os dois\n");
        git.stage(&["a.cs".into()]).unwrap();
        git.continue_operation(&operation, None).unwrap();
        assert_eq!(sandbox.subjects(), ["C", "Conflito", "B", "Dois", "Um"]);
        assert_eq!(git.status().unwrap().operation, None);
    }

    #[test]
    fn says_when_there_is_nothing_to_pick_or_revert() {
        let sandbox = diverged();
        let git = &sandbox.repository;
        sandbox.write("solto.cs", "não é do commit\n");
        let hash = sandbox.hash("outra~2");
        git.cherry_pick(std::slice::from_ref(&hash)).unwrap();
        let error = git.cherry_pick(std::slice::from_ref(&hash)).unwrap_err().to_string();
        assert!(error.contains("já está"), "{error}");
        assert_eq!(git.status().unwrap().operation, None);

        let picked = sandbox.hash("HEAD");
        git.revert(&picked).unwrap();
        assert_eq!(sandbox.subjects()[0], "Revert \"B\"");
        assert!(!sandbox.path().join("b.cs").exists());
        let error = git.revert(&picked).unwrap_err().to_string();
        assert!(error.contains("já foi desfeito"), "{error}");
        assert_eq!(git.status().unwrap().operation, None);
        assert_eq!(sandbox.read("solto.cs"), "não é do commit\n");
    }

    #[test]
    fn changes_in_the_way_are_named() {
        let sandbox = diverged();
        let hash = sandbox.hash("outra~1");
        sandbox.write("a.cs", "sem confirmar\n");
        let error = sandbox.repository.cherry_pick(std::slice::from_ref(&hash)).unwrap_err();
        assert!(error.to_string().contains("a.cs"), "{error}");
        sandbox.git(&["add", "a.cs"]);
        let error = sandbox.repository.cherry_pick(&[hash]).unwrap_err().to_string();
        assert!(error.starts_with("Confirme ou guarde"), "{error}");
        assert_eq!(sandbox.read("a.cs"), "sem confirmar\n");
    }

    #[test]
    fn a_merge_is_undone_whole() {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "um\n", "Um");
        sandbox.git(&["switch", "-qc", "outra"]);
        sandbox.commit("b.cs", "b\n", "B");
        sandbox.commit("c.cs", "c\n", "C");
        sandbox.git(&["switch", "-q", "main"]);
        sandbox.git(&["merge", "-q", "--no-ff", "-m", "Junta", "outra"]);
        sandbox.repository.revert(&sandbox.hash("HEAD")).unwrap();
        assert!(!sandbox.path().join("b.cs").exists() && !sandbox.path().join("c.cs").exists());
    }

    #[test]
    fn a_reset_can_be_undone() {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "um\n", "Um");
        sandbox.commit("a.cs", "dois\n", "Dois");
        let git = &sandbox.repository;
        let first = sandbox.hash("HEAD~1");
        git.reset(&first, ResetMode::Mixed).unwrap();
        assert_eq!((sandbox.subjects().len(), sandbox.read("a.cs").as_str()), (1, "dois\n"));
        assert_eq!(git.status().unwrap().changes.len(), 1);
        git.undo_reset(&first, ResetMode::Mixed).unwrap();
        assert_eq!(sandbox.subjects(), ["Dois", "Um"]);
        assert!(git.status().unwrap().changes.is_empty());

        git.reset(&first, ResetMode::Hard).unwrap();
        assert_eq!(sandbox.read("a.cs"), "um\n");
        // What was written meanwhile is not lost.
        sandbox.write("a.cs", "três\n");
        assert!(git.undo_reset(&first, ResetMode::Hard).is_err());
        assert_eq!(sandbox.read("a.cs"), "três\n");
        sandbox.write("a.cs", "um\n");
        git.undo_reset(&first, ResetMode::Hard).unwrap();
        assert_eq!((sandbox.subjects().len(), sandbox.read("a.cs").as_str()), (2, "dois\n"));
        // It is not the last thing that happened any more.
        assert!(git.undo_reset(&first, ResetMode::Hard).is_err());
    }

    #[test]
    fn tags_travel_to_the_server() {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "um\n", "Um");
        let server = sandbox.with_server();
        let git = &sandbox.repository;
        let target = sandbox.hash("HEAD");
        let tag = |name: &str, message: &str| NewTag {
            name: name.into(),
            message: message.into(),
            target: target.clone(),
        };
        git.create_tag(&tag("v1", " ")).unwrap();
        git.create_tag(&tag("v2", "Segunda versão\n\n# 1 é o número\n")).unwrap();
        assert!(git.create_tag(&tag("v1", "")).unwrap_err().to_string().contains("Já existe"));
        assert!(git.create_tag(&tag("v 3", "")).is_err());
        let kind = |name: &str| sandbox.git(&["cat-file", "-t", name]);
        assert_eq!((kind("v1").trim(), kind("v2").trim()), ("commit", "tag"));
        assert!(sandbox.git(&["cat-file", "-p", "v2"]).contains("# 1 é o número"));

        let network = Network::silent();
        let on_server = || {
            let folder = server.path().to_str().unwrap();
            sandbox.git(&["ls-remote", "--tags", "--refs", folder]).lines().count()
        };
        git.push_tag(&network, "origin", "v2").unwrap();
        assert_eq!(on_server(), 1);
        git.delete_remote_tag(&network, "origin", "v2").unwrap();
        assert_eq!(on_server(), 0);
        git.delete_tag("v2").unwrap();
        let references = git.references().unwrap();
        assert_eq!(references.tags.len(), 1);
        assert_eq!(references.remotes, ["origin"]);
    }
}
