pub mod msbuild;
pub mod nuget;
pub mod project;
pub mod solution;
pub mod testing;
pub mod toolchain;

// Mantém `olaria_core::dotnet::Dotnet` e afins no mesmo lugar de antes.
pub use toolchain::*;
