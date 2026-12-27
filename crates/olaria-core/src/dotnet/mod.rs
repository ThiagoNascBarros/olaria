pub mod build_summary;
pub mod commands;
pub mod configs;
pub mod csproj;
pub mod dependencies;
pub mod global_json;
pub mod items;
pub mod metadata;
pub mod msbuild;
pub mod namespaces;
pub mod nuget;
pub mod project;
pub mod publish;
pub mod solution;
pub mod solution_edit;
pub mod solution_filter;
pub mod solution_projects;
pub mod templates;
pub mod test_explorer;
pub mod testing;
pub mod toolchain;
pub mod types;
pub mod user_secrets;
pub mod watch_output;

// `Dotnet` and its types are the entry point of the domain: `olaria_core::dotnet::Dotnet`.
pub use toolchain::*;
