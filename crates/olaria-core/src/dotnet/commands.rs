//! Arguments of the `dotnet` commands started from menus: compile, clean and restore.

use std::{ffi::OsString, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildKind {
    Build,
    Rebuild,
    Clean,
}

/// `dotnet build`/`clean` of a solution or project, in the format whose errors can be read line
/// by line.
pub fn build_args(kind: BuildKind, target: &Path, release: bool) -> Vec<OsString> {
    let verb = if kind == BuildKind::Clean { "clean" } else { "build" };
    let mut arguments = vec![verb.into(), target.as_os_str().to_owned()];
    let configuration = if release { "Release" } else { "Debug" };
    arguments.extend(["-c".into(), configuration.into(), "-nologo".into()]);
    // The classic format, one line per error, is the one that can be parsed.
    arguments.extend(["-v".into(), "minimal".into(), "-tl:off".into()]);
    if kind == BuildKind::Rebuild {
        arguments.push("--no-incremental".into());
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

    fn text(arguments: Vec<OsString>) -> String {
        let parts: Vec<_> = arguments.iter().map(|part| part.to_string_lossy()).collect();
        parts.join(" ")
    }

    #[test]
    fn builds_the_given_target() {
        let project = Path::new("/p/Loja/Loja.Api.csproj");
        assert_eq!(
            text(build_args(BuildKind::Build, project, false)),
            "build /p/Loja/Loja.Api.csproj -c Debug -nologo -v minimal -tl:off"
        );
        let rebuild = text(build_args(BuildKind::Rebuild, Path::new("/p/Loja.slnx"), true));
        assert_eq!(
            rebuild,
            "build /p/Loja.slnx -c Release -nologo -v minimal -tl:off --no-incremental"
        );
        let clean = text(build_args(BuildKind::Clean, project, false));
        assert!(clean.starts_with("clean /p/Loja/Loja.Api.csproj -c Debug"), "{clean}");
    }

    #[test]
    fn restores_the_given_target() {
        let restore = text(restore_args(Path::new("/p/Loja.slnx")));
        assert_eq!(restore, "restore /p/Loja.slnx -nologo");
    }
}
