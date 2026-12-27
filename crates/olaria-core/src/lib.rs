//! Olaria backend: projects, solutions, documents and preferences.
//!
//! Does not depend on the UI. Everything here is synchronous and may block on disk or on `dotnet`;
//! the caller decides which thread to run it on.

pub mod config;
pub mod debug;
pub mod diagnostics;
pub mod docker;
pub mod dotnet;
pub mod editing;
pub mod files;
pub mod hosting;
pub mod http;
pub mod language;
pub mod navigation;
pub mod protocol;
pub mod support;
pub mod terminal;
pub mod vcs;
