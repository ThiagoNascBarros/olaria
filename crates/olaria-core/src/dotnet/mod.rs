pub mod msbuild;
pub mod nuget;
pub mod project;
pub mod solution;
pub mod testing;
pub mod toolchain;

// O `Dotnet` e seus tipos são a porta de entrada do domínio: `olaria_core::dotnet::Dotnet`.
pub use toolchain::*;
