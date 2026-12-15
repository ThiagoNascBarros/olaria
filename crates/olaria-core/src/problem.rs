//! Erros, avisos e mensagens mostrados na lista de erros.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    pub path: PathBuf,
    /// Linha e coluna a partir de 0.
    pub position: (u32, u32),
}
