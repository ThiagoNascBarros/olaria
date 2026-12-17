//! Olaria backend: projects, solutions, documents and preferences.
//!
//! Does not depend on the UI. Everything here is synchronous and may block on disk or on `dotnet`;
//! the caller decides which thread to run it on.

pub mod config;
pub mod debug;
pub mod dotnet;
pub mod editing;
pub mod http;
pub mod language;
pub mod protocol;
pub mod support;
pub mod terminal;
pub mod vcs;

// Old paths (`olaria_core::git`, `olaria_core::settings`...), kept during the migration.
pub use config::{recent, session, settings};
pub use debug::{breakpoint, dap};
pub use dotnet::{msbuild, nuget, project, solution, testing};
pub use editing::{document, editorconfig, edits, search};
pub use language::{csharp, problem};
pub use protocol::rpc;
pub(crate) use support::fs as fsutil;
pub use support::{fuzzy, process};
pub use vcs::git;
