//! Acesso ao SDK do .NET pela linha de comando.

use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};

use crate::support::process::Cancel;

#[derive(Debug, thiserror::Error)]
pub enum DotnetError {
    #[error("O .NET SDK não foi encontrado. Instale o pacote dotnet-sdk-10.0 e tente de novo.")]
    NotFound,
    #[error("Não foi possível executar o dotnet: {0}")]
    Io(#[from] io::Error),
    #[error("O dotnet terminou com erro (código {code}).{}", detail(.output))]
    Failed { code: i32, output: String },
    #[error("Interrompido.")]
    Cancelled,
    #[error("O dotnet informou uma versão que não reconheço: {0:?}")]
    UnknownVersion(String),
}

fn detail(output: &str) -> String {
    match output.trim() {
        "" => String::new(),
        text => format!("\n{text}"),
    }
}

/// Versão do SDK que o `dotnet` usa na pasta atual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdkVersion {
    pub full: String,
    pub major: u32,
}

impl SdkVersion {
    fn parse(text: &str) -> Option<Self> {
        let full = text.trim();
        let (major, rest) = full.split_once('.')?;
        rest.starts_with(|c: char| c.is_ascii_digit()).then_some(())?;
        Some(Self { full: full.to_owned(), major: major.parse().ok()? })
    }

    /// Identificador usado no `.csproj`, como `net10.0`.
    pub fn framework(&self) -> String {
        format!("net{}.0", self.major)
    }
}

#[derive(Debug, Clone)]
pub struct Dotnet {
    program: PathBuf,
    environment: Vec<(&'static str, &'static str)>,
}

impl Dotnet {
    /// Encontra o `dotnet` no `PATH`, em `DOTNET_ROOT` ou em `~/.dotnet`.
    ///
    /// Um aplicativo aberto pelo menu do sistema não herda o `PATH` configurado no shell.
    pub fn locate(home: &Path) -> Self {
        let path = env::var_os("PATH").unwrap_or_default();
        let root = env::var_os("DOTNET_ROOT").map(PathBuf::from);
        let found = env::split_paths(&path)
            .chain(root)
            .chain([home.join(".dotnet")])
            .map(|dir| dir.join("dotnet"))
            .find(|program| program.is_absolute() && program.is_file());
        Self::new(found.unwrap_or_else(|| "dotnet".into()))
    }

    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self { program: program.into(), environment: Vec::new() }
    }

    /// Acrescenta uma variável de ambiente aos comandos.
    pub fn with_variable(mut self, name: &'static str, value: &'static str) -> Self {
        self.environment.push((name, value));
        self
    }

    /// Deixa este mesmo `dotnet` ao alcance de um programa que o procure sozinho.
    pub fn add_to_environment(&self, command: &mut Command) {
        command.env("DOTNET_CLI_TELEMETRY_OPTOUT", "1").env("DOTNET_NOLOGO", "1");
        let real = self.program.canonicalize().unwrap_or_else(|_| self.program.clone());
        if let Some(dir) = real.parent().filter(|dir| dir.is_absolute()) {
            let path = env::var_os("PATH").unwrap_or_default();
            let dirs = std::iter::once(dir.to_path_buf()).chain(env::split_paths(&path));
            if let Ok(path) = env::join_paths(dirs) {
                command.env("PATH", path);
            }
            command.env("DOTNET_ROOT", dir);
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .env("DOTNET_NOLOGO", "1")
            .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
            .env("DOTNET_SKIP_FIRST_TIME_EXPERIENCE", "1")
            .envs(self.environment.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Executa e devolve a saída inteira, para comandos que respondem em JSON.
    pub fn capture(&self, args: &[&str], cwd: &Path) -> Result<String, DotnetError> {
        let output = self.command().args(args).current_dir(cwd).output().map_err(spawn_error)?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        if output.status.success() {
            return Ok(text);
        }
        let errors = String::from_utf8_lossy(&output.stderr);
        Err(DotnetError::Failed {
            code: output.status.code().unwrap_or(-1),
            output: if errors.trim().is_empty() { text } else { errors.into_owned() },
        })
    }

    /// Caminho do programa, para abri-lo em um terminal.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Versão que valeria para um projeto em `cwd`, respeitando um `global.json` acima dela.
    pub fn sdk_version(&self, cwd: &Path) -> Result<SdkVersion, DotnetError> {
        let output =
            self.command().arg("--version").current_dir(cwd).output().map_err(spawn_error)?;
        let text = String::from_utf8_lossy(&output.stdout);
        if !output.status.success() {
            return Err(DotnetError::Failed {
                code: output.status.code().unwrap_or(-1),
                output: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        SdkVersion::parse(&text).ok_or_else(|| DotnetError::UnknownVersion(text.trim().to_owned()))
    }

    /// Executa o `dotnet` e entrega cada linha de saída assim que ela chega.
    ///
    /// `on_line` é chamada de duas threads, uma por fluxo, para que nenhum dos dois encha o
    /// buffer e trave o processo.
    pub fn run(
        &self,
        args: &[OsString],
        cwd: &Path,
        on_line: &(dyn Fn(String) + Sync),
    ) -> Result<(), DotnetError> {
        self.run_until(args, cwd, &Cancel::default(), on_line)
    }

    /// Como [`Dotnet::run`], mas pode ser interrompido.
    pub fn run_until(
        &self,
        args: &[OsString],
        cwd: &Path,
        cancel: &Cancel,
        on_line: &(dyn Fn(String) + Sync),
    ) -> Result<(), DotnetError> {
        on_line(format!("> dotnet {}", display_args(args)));
        let mut command = self.command();
        Cancel::isolate(command.args(args).current_dir(cwd));
        // Os nós que o MSBuild deixa abertos herdariam a saída e a espera não terminaria.
        command.env("MSBUILDDISABLENODEREUSE", "1").env("UseSharedCompilation", "false");
        let mut child = command.spawn().map_err(spawn_error)?;
        cancel.started(child.id());
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());

        let (output, errors) = thread::scope(|scope| {
            let errors = scope.spawn(|| read_lines(stderr, on_line));
            (read_lines(stdout, on_line), errors.join().unwrap_or_default())
        });

        let status = child.wait()?;
        cancel.finished();
        if cancel.is_cancelled() {
            return Err(DotnetError::Cancelled);
        }
        if status.success() {
            return Ok(());
        }
        // Parte dos comandos do dotnet relata a falha só na saída padrão.
        let output = if errors.trim().is_empty() { output } else { errors };
        Err(DotnetError::Failed { code: status.code().unwrap_or(-1), output })
    }
}

fn spawn_error(error: io::Error) -> DotnetError {
    match error.kind() {
        io::ErrorKind::NotFound => DotnetError::NotFound,
        _ => DotnetError::Io(error),
    }
}

fn display_args(args: &[OsString]) -> String {
    let quote = |arg: &OsStr| {
        let text = arg.to_string_lossy();
        if text.contains(' ') { format!("\"{text}\"") } else { text.into_owned() }
    };
    args.iter().map(|arg| quote(arg)).collect::<Vec<_>>().join(" ")
}

fn read_lines(stream: Option<impl Read>, on_line: &(dyn Fn(String) + Sync)) -> String {
    let mut all = String::new();
    let Some(stream) = stream else { return all };
    let mut reader = BufReader::new(stream);
    let mut buffer = Vec::new();
    // `lines()` pararia em bytes que não são UTF-8 e deixaria o processo preso no pipe.
    while matches!(reader.read_until(b'\n', &mut buffer), Ok(read) if read > 0) {
        let line = String::from_utf8_lossy(&buffer).trim_end().to_owned();
        all.push_str(&line);
        all.push('\n');
        if !line.is_empty() {
            on_line(line);
        }
        buffer.clear();
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdk_version_gives_framework() {
        let version = SdkVersion::parse("10.0.116\n").unwrap();
        assert_eq!(version.framework(), "net10.0");
        assert_eq!(version.full, "10.0.116");
    }

    #[test]
    fn sdk_version_accepts_preview_and_rejects_noise() {
        assert_eq!(SdkVersion::parse("11.0.100-rc.1").unwrap().major, 11);
        assert_eq!(SdkVersion::parse("erro"), None);
        assert_eq!(SdkVersion::parse(""), None);
    }

    #[test]
    fn missing_program_is_reported_as_not_found() {
        let error = Dotnet::new("/nao/existe/dotnet").sdk_version(Path::new("/")).unwrap_err();
        assert!(matches!(error, DotnetError::NotFound));
    }
}
