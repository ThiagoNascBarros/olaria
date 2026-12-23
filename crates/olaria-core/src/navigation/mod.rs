//! "Ir para Tudo" (Go to all) and Navigate backward/forward, as in Visual Studio.

pub mod history;
pub mod query;
pub mod symbols;

pub use history::{History, Place};
pub use query::{Filter, Query};
pub use symbols::{Symbol, SymbolKind};
