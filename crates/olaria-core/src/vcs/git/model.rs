//! Tipos públicos do Git: erro, mudanças, commits e branches.

use std::{io, path::PathBuf};

use jiff::Timestamp;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("O Git não foi encontrado. Instale o pacote git para usar o controle de versão.")]
    NotFound,
    #[error("{0}")]
    Failed(String),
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
    /// Relativo à raiz do repositório.
    pub path: PathBuf,
    /// Nome antigo, quando foi renomeado.
    pub original: Option<PathBuf>,
    pub kind: ChangeKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// `None` fora de uma branch, como depois de um checkout de commit.
    pub branch: Option<String>,
    pub has_commits: bool,
    pub upstream: Option<String>,
    /// Commits que só existem aqui.
    pub ahead: usize,
    /// Commits que só existem no servidor.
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
    /// Sem o nome do servidor, para uma branch que só existe lá.
    pub name: String,
    pub is_current: bool,
    pub is_remote: bool,
}
