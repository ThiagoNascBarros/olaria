//! Arguments of the `dotnet` commands started from menus: compile, clean and restore.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::configs::BuildStep;

/// How much MSBuild writes, as in Visual Studio's "Verbosidade da saída do build do projeto".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verbosity {
    Quiet,
    #[default]
    Minimal,
    Normal,
    Detailed,
    Diagnostic,
}

impl Verbosity {
    pub const ALL: [Self; 5] =
        [Self::Quiet, Self::Minimal, Self::Normal, Self::Detailed, Self::Diagnostic];

    pub fn label(self) -> &'static str {
        match self {
            Self::Quiet => "Silenciosa",
            Self::Minimal => "Mínima",
            Self::Normal => "Normal",
            Self::Detailed => "Detalhada",
            Self::Diagnostic => "Diagnóstico",
        }
    }

    pub fn flag(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Minimal => "minimal",
            Self::Normal => "normal",
            Self::Detailed => "detailed",
            Self::Diagnostic => "diagnostic",
        }
    }
}

/// Options › Projetos e Soluções › Compilar e Executar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildOptions {
    pub verbosity: Verbosity,
    /// Each build also writes an MSBuild binary log.
    pub binlog: bool,
}

/// Where the binary log of a build of `target` goes: `obj/olaria/` of the solution folder, which
/// `obj/` already keeps out of Git.
pub fn binlog_path(root: &Path, target: &Path, stamp: &str) -> PathBuf {
    let name = target.file_stem().unwrap_or_default().to_string_lossy();
    root.join("obj").join("olaria").join(format!("{name}-{stamp}.binlog"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildKind {
    Build,
    Rebuild,
    Clean,
}

/// `dotnet build`/`clean` of a solution or project, in the format whose errors can be read line
/// by line, whatever the verbosity.
pub fn build_args(
    kind: BuildKind,
    step: &BuildStep,
    verbosity: Verbosity,
    binlog: Option<&Path>,
) -> Vec<OsString> {
    let verb = if kind == BuildKind::Clean { "clean" } else { "build" };
    let mut arguments = vec![verb.into(), step.target.as_os_str().to_owned()];
    arguments.extend(["-c".into(), step.configuration.clone().into()]);
    if let Some(platform) = &step.platform {
        arguments.push(format!("-p:Platform={platform}").into());
    }
    arguments.push("-nologo".into());
    // The classic format, one line per error, is the one that can be parsed.
    arguments.extend(["-v".into(), verbosity.flag().into(), "-tl:off".into()]);
    if kind == BuildKind::Rebuild {
        arguments.push("--no-incremental".into());
    }
    if let Some(binlog) = binlog {
        let mut flag = OsString::from("-bl:");
        flag.push(binlog);
        arguments.push(flag);
    }
    arguments
}

/// `dotnet restore` of a solution or project.
pub fn restore_args(target: &Path) -> Vec<OsString> {
    vec!["restore".into(), target.as_os_str().to_owned(), "-nologo".into()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dotnet::configs::BuildConfig;

    fn step(target: &str, configuration: &str, platform: &str) -> BuildStep {
        BuildStep::project(Path::new(target), &BuildConfig::new(configuration, platform))
    }

    fn text(arguments: Vec<OsString>) -> String {
        let parts: Vec<_> = arguments.iter().map(|part| part.to_string_lossy()).collect();
        parts.join(" ")
    }

    fn args(kind: BuildKind, step: &BuildStep) -> Vec<OsString> {
        build_args(kind, step, Verbosity::Minimal, None)
    }

    #[test]
    fn verbosity_and_binary_log_reach_msbuild() {
        let project = &step("/p/Loja/Loja.Api.csproj", "Debug", "Any CPU");
        let log = binlog_path(Path::new("/p"), Path::new("/p/Loja.slnx"), "20261226-101500");
        assert_eq!(log, Path::new("/p/obj/olaria/Loja-20261226-101500.binlog"));
        let detailed = text(build_args(BuildKind::Build, project, Verbosity::Detailed, Some(&log)));
        assert_eq!(
            detailed,
            "build /p/Loja/Loja.Api.csproj -c Debug -nologo -v detailed -tl:off \
             -bl:/p/obj/olaria/Loja-20261226-101500.binlog"
        );
        let quiet = text(build_args(BuildKind::Clean, project, Verbosity::Quiet, None));
        assert!(quiet.ends_with("-v quiet -tl:off"), "{quiet}");
        let labels: Vec<_> = Verbosity::ALL.iter().map(|it| it.label()).collect();
        assert_eq!(labels, ["Silenciosa", "Mínima", "Normal", "Detalhada", "Diagnóstico"]);
        let options: BuildOptions = serde_json::from_str(r#"{"verbosity":"diagnostic"}"#).unwrap();
        assert_eq!(options, BuildOptions { verbosity: Verbosity::Diagnostic, binlog: false });
    }

    #[test]
    fn builds_the_given_target() {
        let project = &step("/p/Loja/Loja.Api.csproj", "Debug", "Any CPU");
        assert_eq!(
            text(args(BuildKind::Build, project)),
            "build /p/Loja/Loja.Api.csproj -c Debug -nologo -v minimal -tl:off"
        );
        let rebuild = text(args(BuildKind::Rebuild, &step("/p/Loja.slnx", "Release", "AnyCPU")));
        assert_eq!(
            rebuild,
            "build /p/Loja.slnx -c Release -nologo -v minimal -tl:off --no-incremental"
        );
        let clean = text(args(BuildKind::Clean, project));
        assert!(clean.starts_with("clean /p/Loja/Loja.Api.csproj -c Debug"), "{clean}");
        let x64 = text(args(BuildKind::Build, &step("/p/A.csproj", "Staging", "x64")));
        assert!(x64.starts_with("build /p/A.csproj -c Staging -p:Platform=x64 -nologo"), "{x64}");
    }

    #[test]
    fn restores_the_given_target() {
        let restore = text(restore_args(Path::new("/p/Loja.slnx")));
        assert_eq!(restore, "restore /p/Loja.slnx -nologo");
    }
}
