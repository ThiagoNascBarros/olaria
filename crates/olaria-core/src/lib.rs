//! Backend da Olaria: projetos, soluções, documentos e preferências.
//!
//! Não depende da interface. Tudo aqui é síncrono e pode bloquear em disco ou no `dotnet`;
//! quem chama decide em que thread rodar.

pub mod breakpoint;
pub mod csharp;
pub mod dap;
pub mod document;
pub mod dotnet;
pub mod editorconfig;
pub mod edits;
mod fsutil;
pub mod fuzzy;
pub mod git;
pub mod http;
pub mod msbuild;
pub mod nuget;
pub mod problem;
pub mod process;
pub mod project;
pub mod recent;
pub mod rpc;
pub mod search;
pub mod session;
pub mod settings;
pub mod solution;
pub mod terminal;
pub mod testing;
