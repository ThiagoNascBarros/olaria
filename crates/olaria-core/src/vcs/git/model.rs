//! Public Git types: error, changes, commits and branches.

use std::{io, path::PathBuf};

use jiff::Timestamp;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("O Git não foi encontrado. Instale o pacote git para usar o controle de versão.")]
    NotFound,
    #[error("{0}")]
    Failed(String),
    /// A command stopped halfway.
    #[error("Há conflitos para resolver.")]
    Conflicts,
    /// A push that would lose commits of the server.
    #[error("O remoto tem commits que você não tem.")]
    Rejected,
    /// Files with changes that a checkout would lose.
    #[error("Há alterações que seriam perdidas ao trocar de branch.")]
    WouldOverwrite(Vec<PathBuf>),
    /// Deleting this branch would lose its commits.
    #[error("A branch {0} tem commits que não estão em nenhuma outra.")]
    NotMerged(String),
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
    /// A merge or the like that stopped halfway.
    pub operation: Option<super::Operation>,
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
