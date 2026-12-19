//! Errors, warnings and messages shown in the error list.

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
    /// Line and column starting at 0.
    pub position: (u32, u32),
}
