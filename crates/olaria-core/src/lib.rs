//! Backend da Olaria: projetos, soluções, documentos e preferências.
//!
//! Não depende da interface. Tudo aqui é síncrono e pode bloquear em disco ou no `dotnet`;
//! quem chama decide em que thread rodar.

pub mod dotnet;
pub mod project;
pub mod solution;
