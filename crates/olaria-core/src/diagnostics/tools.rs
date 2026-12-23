//! The tools of .NET that measure a program, downloaded once from NuGet.

use std::{
    fs::File,
    io::{self, Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

use rustix::process::{Pid, Signal, kill_process};

use super::{cpu_profile::CpuProfile, heap::Snapshot};
use crate::dotnet::{Dotnet, DotnetError};

/// Version tested with Olaria, the same for all of them.
const VERSION: &str = "11.0.756701";
const COUNTERS: &str = "dotnet-counters";
const TRACE: &str = "dotnet-trace";
const DUMP: &str = "dotnet-gcdump";

/// Where the tools are.
#[derive(Debug, Clone)]
pub struct Toolbox {
    dir: PathBuf,
}

impl Toolbox {
    pub fn new(tools_dir: &Path) -> Self {
        Self { dir: tools_dir.join(format!("diagnosticos-{VERSION}")) }
    }

    pub fn is_installed(&self) -> bool {
        [COUNTERS, TRACE, DUMP].iter().all(|tool| self.dir.join(tool).is_file())
    }

    /// Downloads what is missing.
    pub fn install(
        &self,
        dotnet: &Dotnet,
        on_line: &(dyn Fn(String) + Sync),
    ) -> Result<(), DotnetError> {
        for tool in [COUNTERS, TRACE, DUMP] {
            if !self.dir.join(tool).is_file() {
                dotnet.install_tool(tool, VERSION, &self.dir, on_line)?;
            }
        }
        Ok(())
    }

    fn command(&self, tool: &str, dotnet: &Dotnet, arguments: &[&str]) -> Command {
        let mut command = Command::new(self.dir.join(tool));
        dotnet.add_to_environment(&mut command);
        command.args(arguments).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command
    }

    /// Starts reading the counters of a program.
    pub fn count(&self, dotnet: &Dotnet, process: i64) -> io::Result<Counting> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("contadores.json");
        let (process, file) = (process.to_string(), path.to_string_lossy().into_owned());
        let arguments = [
            "collect",
            "-p",
            &process,
            "--format",
            "json",
            "--refresh-interval",
            "1",
            "--counters",
            "System.Runtime",
            "-o",
            &file,
        ];
        let mut command = self.command(COUNTERS, dotnet, &arguments);
        let child = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        Ok(Counting { child, path, at: 0, _folder: folder })
    }

    /// Writes what is in the memory of a program to `file`, and reads it.
    ///
    /// The program makes a collection for it, so it waits while the debugger has it stopped.
    pub fn snapshot(&self, dotnet: &Dotnet, process: i64, file: &Path) -> Result<Snapshot, String> {
        let (process, target) = (process.to_string(), file.to_string_lossy());
        run(self.command(DUMP, dotnet, &["collect", "-p", &process, "-o", &target]))?;
        self.read_snapshot(dotnet, file)
    }

    pub fn read_snapshot(&self, dotnet: &Dotnet, file: &Path) -> Result<Snapshot, String> {
        let report = run(self.command(DUMP, dotnet, &["report", &file.to_string_lossy()]))?;
        let snapshot = Snapshot::parse(&report);
        match snapshot.types.is_empty() {
            true => Err("o instantâneo está vazio".into()),
            false => Ok(snapshot),
        }
    }

    /// Starts recording where the time of a program goes. `file` ends in `.speedscope.json`.
    pub fn trace(&self, dotnet: &Dotnet, process: i64, file: &Path) -> io::Result<Tracing> {
        let folder = tempfile::tempdir()?;
        let raw = folder.path().join("perfil.nettrace");
        let (process, target) = (process.to_string(), raw.to_string_lossy());
        let arguments = ["collect", "-p", &process, "--format", "Speedscope", "-o", &target];
        let child = self.command(TRACE, dotnet, &arguments).spawn()?;
        Ok(Tracing { child: Some(child), folder, file: file.to_path_buf() })
    }
}

/// Runs to the end. Returns what it wrote.
fn run(mut command: Command) -> Result<String, String> {
    let output = command.output().map_err(|error| error.to_string())?;
    outcome(output.status.success(), &output.stdout, &output.stderr)
}

fn outcome(succeeded: bool, output: &[u8], errors: &[u8]) -> Result<String, String> {
    let output = String::from_utf8_lossy(output).into_owned();
    if succeeded {
        return Ok(output);
    }
    let errors = String::from_utf8_lossy(errors);
    let message = if errors.trim().is_empty() { output.trim() } else { errors.trim() };
    // The first line says what happened; the others are details of the tool.
    Err(message.lines().next().unwrap_or("a ferramenta falhou").to_owned())
}

/// The counters being read. Dropping it stops.
pub struct Counting {
    child: Child,
    path: PathBuf,
    /// How much of the file was read.
    at: u64,
    _folder: tempfile::TempDir,
}

impl Counting {
    /// What was written since the last time.
    pub fn read(&mut self) -> String {
        let mut bytes = Vec::new();
        let reading = File::open(&self.path).and_then(|mut file| {
            file.seek(SeekFrom::Start(self.at))?;
            file.read_to_end(&mut bytes)
        });
        // Part of a letter waits for the rest.
        let whole = match str::from_utf8(&bytes) {
            Ok(_) => bytes.len(),
            Err(error) => error.valid_up_to(),
        };
        if reading.is_err() || whole == 0 {
            return String::new();
        }
        self.at += whole as u64;
        String::from_utf8_lossy(&bytes[..whole]).into_owned()
    }
}

impl Drop for Counting {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// A recording in progress. Dropping it gives up on it.
pub struct Tracing {
    child: Option<Child>,
    folder: tempfile::TempDir,
    file: PathBuf,
}

impl Tracing {
    /// Whether the program ended, and the recording with it.
    pub fn is_over(&mut self) -> bool {
        self.child.as_mut().is_none_or(|child| !matches!(child.try_wait(), Ok(None)))
    }

    /// Stops recording and reads the result. May take a while.
    pub fn finish(mut self) -> Result<CpuProfile, String> {
        let Some(child) = self.child.take() else { return Err("a gravação terminou".into()) };
        // As Ctrl+C: it asks the runtime for the names of the functions before ending.
        signal(&child, Signal::INT);
        let output = child.wait_with_output().map_err(|error| error.to_string())?;
        outcome(output.status.success(), &output.stdout, &output.stderr)?;
        let made = self.folder.path().join("perfil.speedscope.json");
        let text = std::fs::read_to_string(made).map_err(|error| error.to_string())?;
        std::fs::write(&self.file, &text).map_err(|error| error.to_string())?;
        CpuProfile::parse(&text)
    }
}

impl Drop for Tracing {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            // The runtime has to know that nobody is recording anymore.
            signal(&child, Signal::INT);
            std::thread::spawn(move || child.wait());
        }
    }
}

fn signal(child: &Child, signal: Signal) {
    if let Some(process) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
        kill_process(process, signal).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// A program in the place of a tool.
    fn fake(folder: &Path, name: &str, script: &str) {
        std::fs::create_dir_all(folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn installs_only_what_is_missing() {
        let folder = tempfile::tempdir().unwrap();
        let tools = Toolbox::new(folder.path());
        fake(folder.path(), "dotnet", "echo \"$3 $5\" >> \"$7/../pedidos\"; touch \"$7/$3\"");
        fake(&tools.dir, COUNTERS, "");
        assert!(!tools.is_installed());
        tools.install(&Dotnet::new(folder.path().join("dotnet")), &|_| {}).unwrap();
        let asked = std::fs::read_to_string(folder.path().join("pedidos")).unwrap();
        assert_eq!(asked, format!("{TRACE} {VERSION}\n{DUMP} {VERSION}\n"));
        assert!(tools.is_installed());
    }

    #[test]
    fn says_why_a_tool_failed() {
        let folder = tempfile::tempdir().unwrap();
        let tools = Toolbox::new(folder.path());
        let dotnet = Dotnet::new("dotnet");
        fake(&tools.dir, DUMP, "echo '[ERROR] sem processo' >&2; echo detalhe >&2; exit 1");
        let failed = tools.snapshot(&dotnet, 1, &folder.path().join("a.gcdump"));
        assert_eq!(failed, Err("[ERROR] sem processo".to_owned()));
        fake(&tools.dir, DUMP, "echo '  24  2  Loja.Forno  [L.dll]'");
        let read = tools.snapshot(&dotnet, 1, &folder.path().join("a.gcdump")).unwrap();
        assert_eq!(read.types[0].bytes, 48);
    }

    #[test]
    fn reads_the_counters_as_they_are_written() {
        let folder = tempfile::tempdir().unwrap();
        let tools = Toolbox::new(folder.path());
        // The file is the last argument.
        fake(&tools.dir, COUNTERS, "for it; do f=$it; done; printf abc > \"$f\"; exec sleep 60");
        let mut counting = tools.count(&Dotnet::new("dotnet"), 1).unwrap();
        while counting.at == 0 {
            let text = counting.read();
            assert!(text.is_empty() || text == "abc");
            std::thread::yield_now();
        }
        assert_eq!(counting.read(), "");
    }
}
