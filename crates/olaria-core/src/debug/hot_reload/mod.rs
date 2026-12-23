//! "Recarga Dinâmica" with the debugger (OLARIA-054): saving changes the program that is running,
//! even while it is stopped.
//!
//! `dotnet watch` compiles what changed ([`agent`]) and `netcoredbg` applies it. It only does that
//! in its other protocol, so the [`adapter`] answers the requests of the usual one with it. The
//! program is held before its first line ([`port`]) for the debugger to arrive in time.

mod adapter;
mod agent;
mod lines;
mod mi;
mod port;

pub use lines::Sources;
pub use port::{App, Port};

pub(super) use adapter::Adapter;

/// The event with the result of a change, besides the ones of the debug adapter protocol.
pub const APPLIED: &str = "olaria/applied";
/// The request to keep the changes until [`APPLY`], with `hold`.
pub const HOLD: &str = "olaria/hold";
/// The request to apply the changes that were kept, or the next one when there is none.
pub const APPLY: &str = "olaria/apply";
