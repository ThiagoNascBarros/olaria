//! What Git left halfway, waiting for conflicts to be solved: a merge, a rebase and the like.

use std::{fs, path::Path};

use super::{GitError, Repository};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    Merge,
    /// At which commit it stopped, starting at 1.
    Rebase {
        step: usize,
        total: usize,
    },
    CherryPick,
    Revert,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub kind: OperationKind,
    /// The branch being rebased, which is not checked out meanwhile.
    pub branch: Option<String>,
    /// What Git suggests for the commit.
    pub message: Option<String>,
}

impl OperationKind {
    pub(super) fn command(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Rebase { .. } => "rebase",
            Self::CherryPick => "cherry-pick",
            Self::Revert => "revert",
        }
    }
}

fn read(folder: &Path, name: &str) -> Option<String> {
    Some(fs::read_to_string(folder.join(name)).ok()?.trim().to_owned())
}

/// What is going on according to the files in the folder of Git.
fn find(folder: &Path) -> Option<Operation> {
    let number = |folder: &Path, name| read(folder, name)?.parse().ok();
    // A rebase stops with the files of a cherry-pick, so it comes first.
    for (name, step, total) in [("rebase-merge", "msgnum", "end"), ("rebase-apply", "next", "last")]
    {
        let folder = folder.join(name);
        if folder.is_dir() {
            let step = number(&folder, step).unwrap_or(1);
            let kind =
                OperationKind::Rebase { step, total: number(&folder, total).unwrap_or(step) };
            let branch = read(&folder, "head-name");
            let branch = branch.map(|it| it.trim_start_matches("refs/heads/").to_owned());
            return Some(Operation { kind, branch, message: None });
        }
    }
    let kinds = [
        ("MERGE_HEAD", OperationKind::Merge),
        ("CHERRY_PICK_HEAD", OperationKind::CherryPick),
        ("REVERT_HEAD", OperationKind::Revert),
    ];
    let (_, kind) = kinds.into_iter().find(|(name, _)| folder.join(name).exists())?;
    let message = read(folder, "MERGE_MSG").map(|text| {
        let lines: Vec<_> = text.lines().filter(|line| !line.starts_with('#')).collect();
        lines.join("\n").trim().to_owned()
    });
    Some(Operation { kind, branch: None, message: message.filter(|text| !text.is_empty()) })
}

impl Repository {
    pub(super) fn operation(&self) -> Result<Option<Operation>, GitError> {
        let folder = self.run(["rev-parse", "--absolute-git-dir"])?;
        Ok(find(Path::new(String::from_utf8_lossy(&folder).trim_end_matches('\n'))))
    }

    /// Goes on after the conflicts were solved and staged. `message` is for the commit of a merge;
    /// without it, Git's suggestion is used.
    pub fn continue_operation(
        &self,
        operation: &Operation,
        message: Option<&str>,
    ) -> Result<(), GitError> {
        if !self.status()?.conflicts.is_empty() {
            return Err(GitError::Failed("Ainda há arquivos com conflitos.".into()));
        }
        match message {
            Some(message) if operation.kind == OperationKind::Merge => self.commit(message),
            _ => self.start(&[operation.kind.command(), "--continue"]),
        }
    }

    /// Leaves out the commit where it stopped. A merge has none.
    pub fn skip_step(&self, operation: &Operation) -> Result<(), GitError> {
        self.start(&[operation.kind.command(), "--skip"])
    }

    /// Goes back to how it was before.
    pub fn abort_operation(&self, operation: &Operation) -> Result<(), GitError> {
        self.run([operation.kind.command(), "--abort"]).map(drop)
    }
}
