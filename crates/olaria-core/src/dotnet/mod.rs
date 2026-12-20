pub mod commands;
pub mod csproj;
pub mod dependencies;
pub mod items;
pub mod msbuild;
pub mod namespaces;
pub mod nuget;
pub mod project;
pub mod solution;
pub mod solution_edit;
pub mod solution_projects;
pub mod templates;
pub mod testing;
pub mod toolchain;
pub mod types;

// `Dotnet` and its types are the entry point of the domain: `olaria_core::dotnet::Dotnet`.
pub use toolchain::*;
