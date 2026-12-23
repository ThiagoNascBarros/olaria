//! Public Git types: error, changes, commits and branches.

use std::{io, path::PathBuf};

use jiff::Timestamp;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("O Git não foi encontrado. Instale o pacote git para usar o controle de versão.")]
    NotFound,
    #[error("{0}")]
    Failed(String),
    /// A push that would lose commits of the server.
    #[error("O remoto tem commits que você não tem.")]
    Rejected,
    #[error("Operação cancelada.")]
    Cancelled,
    #[error("Não foi possível executar o Git: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

impl ChangeKind {
    pub fn letter(self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Added | Self::Untracked => "A",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Conflicted => "!",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Relative to the repository root.
    pub path: PathBuf,
    /// Old name, when it was renamed.
    pub original: Option<PathBuf>,
    pub kind: ChangeKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// `None` outside a branch, like after checking out a commit.
    pub branch: Option<String>,
    pub has_commits: bool,
    pub upstream: Option<String>,
    /// Commits that only exist here.
    pub ahead: usize,
    /// Commits that only exist on the server.
    pub behind: usize,
    pub staged: Vec<Change>,
    pub changes: Vec<Change>,
    pub conflicts: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub subject: String,
    pub author: String,
    pub time: Timestamp,
}

impl Commit {
    pub fn short_hash(&self) -> &str {
        self.hash.get(..7).unwrap_or(&self.hash)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// Without the server name, for a branch that only exists there.
    pub name: String,
    pub is_current: bool,
    pub is_remote: bool,
}
