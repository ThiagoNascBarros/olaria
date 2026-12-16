//! Backend da Olaria: projetos, soluções, documentos e preferências.
//!
//! Não depende da interface. Tudo aqui é síncrono e pode bloquear em disco ou no `dotnet`;
//! quem chama decide em que thread rodar.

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
