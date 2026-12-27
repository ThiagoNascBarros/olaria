//! Docker (OLARIA-070): the files Visual Studio generates for a project (`Dockerfile`,
//! `.dockerignore`, `docker-compose.yml`, the "Container (Dockerfile)" profile) and the `docker`
//! commands behind running, debugging and the "Contêineres" window.

pub mod cli;
pub mod files;

pub use cli::{Container, Details, Docker, FileEntry, PortMap, RunSpec};
pub use files::{DockerTarget, image_name};
