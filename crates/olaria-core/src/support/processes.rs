//! The running processes, read from `/proc`, for "Anexar ao Processo".

use std::{
    collections::HashMap,
    os::unix::fs::MetadataExt as _,
    path::{Path, PathBuf},
};

use rustix::process::{Pid, Signal, kill_process};

/// A running process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Process {
    pub id: i32,
    /// Name of the program, without the folder.
    pub name: String,
    /// Assembly of a .NET program, such as `Api` for `dotnet /src/bin/Api.dll`.
    pub assembly: Option<String>,
    pub user: String,
    /// Whether it runs as the current user: only those can be debugged.
    pub is_mine: bool,
    pub arguments: Vec<String>,
}

impl Process {
    pub fn is_dotnet(&self) -> bool {
        self.assembly.is_some()
    }

    pub fn command_line(&self) -> String {
        self.arguments.join(" ")
    }

    /// Whether every word of the filter shows up in some column.
    pub fn matches(&self, filter: &str) -> bool {
        let row = format!(
            "{} {} {} {} {}",
            self.name,
            self.id,
            self.assembly.as_deref().unwrap_or_default(),
            self.user,
            self.command_line()
        );
        let row = row.to_lowercase();
        filter.to_lowercase().split_whitespace().all(|word| row.contains(word))
    }
}

/// The processes of the machine, in no particular order. Kernel threads are left out.
pub fn list() -> Vec<Process> {
    let own = std::fs::metadata("/proc/self").map(|own| own.uid()).unwrap_or_default();
    let users = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    list_in(Path::new("/proc"), &parse_users(&users), own)
}

/// Whether the program is still there, and not just waiting for its parent to notice its end.
pub fn is_running(process: i64) -> bool {
    std::fs::read_to_string(format!("/proc/{process}/stat")).is_ok_and(|stat| {
        // The name, in parentheses, can have anything.
        stat.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with(['Z', 'X']))
    })
}

/// Asks a program to end, as closing its terminal would.
pub fn end(process: i64) {
    let process = i32::try_from(process).ok().and_then(Pid::from_raw);
    if let Some(process) = process {
        kill_process(process, Signal::TERM).ok();
    }
}

/// Puts first the processes of these projects, then the .NET ones, each group by name.
pub fn sort(processes: &mut [Process], projects: &[String]) {
    processes.sort_by_cached_key(|process| {
        let is_project = process.assembly.as_ref().is_some_and(|name| projects.contains(name));
        (!is_project, !process.is_dotnet(), process.name.to_lowercase(), process.id)
    });
}

fn parse_users(passwd: &str) -> HashMap<u32, String> {
    let user = |line: &str| {
        let mut fields = line.split(':');
        let name = fields.next()?.to_owned();
        Some((fields.nth(1)?.parse().ok()?, name))
    };
    passwd.lines().filter_map(user).collect()
}

fn list_in(proc: &Path, users: &HashMap<u32, String>, own: u32) -> Vec<Process> {
    let Ok(entries) = std::fs::read_dir(proc) else { return Vec::new() };
    let ids = entries.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok());
    ids.filter_map(|id: i32| {
        // It may end while being read.
        let folder = proc.join(id.to_string());
        let owner = std::fs::metadata(&folder).ok()?.uid();
        let line = std::fs::read(folder.join("cmdline")).ok()?;
        let arguments: Vec<String> = line
            .split(|byte| *byte == 0)
            .map(|argument| String::from_utf8_lossy(argument).into_owned())
            .collect();
        let arguments: Vec<String> = match arguments.split_last() {
            Some((last, others)) if last.is_empty() => others.to_vec(),
            _ => arguments,
        };
        let first = arguments.first().filter(|first| !first.is_empty())?;
        let name = file_name(first);
        // The memory map of someone else's process cannot be read: the name has to do.
        let has_runtime = match std::fs::read_to_string(folder.join("maps")) {
            Ok(maps) => maps.contains("libcoreclr.so"),
            Err(_) => name == "dotnet",
        };
        let assembly = has_runtime.then(|| assembly(&name, &arguments));
        let user = users.get(&owner).cloned().unwrap_or_else(|| owner.to_string());
        Some(Process { id, name, assembly, user, is_mine: owner == own, arguments })
    })
    .collect()
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// `dotnet run` is the CLI itself, named after its command; the program is another process.
fn assembly(name: &str, arguments: &[String]) -> String {
    if name != "dotnet" {
        return name.to_owned();
    }
    let library = arguments
        .iter()
        .skip(1)
        .map(PathBuf::from)
        .find(|argument| argument.extension().is_some_and(|extension| extension == "dll"));
    match (library, arguments.get(1)) {
        (Some(library), _) => library.file_stem().unwrap_or_default().to_string_lossy().into(),
        (None, Some(command)) => format!("dotnet {command}"),
        (None, None) => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(proc: &Path, id: &str, arguments: &[&str], maps: Option<&str>) {
        let folder = proc.join(id);
        std::fs::create_dir_all(&folder).unwrap();
        let line: String = arguments.iter().map(|argument| format!("{argument}\0")).collect();
        std::fs::write(folder.join("cmdline"), line).unwrap();
        if let Some(maps) = maps {
            std::fs::write(folder.join("maps"), maps).unwrap();
        }
    }

    #[test]
    fn finds_the_dotnet_programs_and_names_them() {
        let proc = tempfile::tempdir().unwrap();
        let runtime = Some("7f00 r-xp /usr/lib/dotnet/shared/10.0.0/libcoreclr.so\n");
        fake(proc.path(), "10", &["/src/Api/bin/Debug/net10.0/Api", "--urls", "x"], runtime);
        fake(proc.path(), "11", &["dotnet", "/src/bin/Worker.dll"], runtime);
        fake(proc.path(), "12", &["dotnet", "run", "--project", "Api"], runtime);
        fake(proc.path(), "13", &["/usr/bin/bash"], Some("7f00 r-xp /usr/lib/libc.so\n"));
        // A kernel thread, and something that is not a process.
        fake(proc.path(), "14", &[], None);
        fake(proc.path(), "sys", &["x"], None);

        let own = std::fs::metadata(proc.path()).unwrap().uid();
        let users = parse_users(&format!("root:x:4242:0:root:/root:/bin/sh\nana:x:{own}:1::/:\n"));
        let mut found = list_in(proc.path(), &users, own);
        sort(&mut found, &["Worker".to_owned()]);
        let names: Vec<_> =
            found.iter().map(|process| (process.id, process.assembly.as_deref())).collect();
        assert_eq!(
            names,
            [(11, Some("Worker")), (10, Some("Api")), (12, Some("dotnet run")), (13, None)]
        );
        assert!(found.iter().all(|process| process.is_mine && process.user == "ana"));
        assert_eq!(found[2].command_line(), "dotnet run --project Api");

        let others = list_in(proc.path(), &users, own + 1);
        assert!(others.iter().all(|process| !process.is_mine));
    }

    #[test]
    fn the_filter_looks_at_every_column() {
        let process = Process {
            id: 4312,
            name: "dotnet".into(),
            assembly: Some("Api".into()),
            user: "ana".into(),
            is_mine: true,
            arguments: vec!["dotnet".into(), "/src/Api.dll".into()],
        };
        for filter in ["", "api", "431", "ANA", "src dotnet"] {
            assert!(process.matches(filter), "{filter}");
        }
        assert!(!process.matches("worker"));
    }

    #[test]
    fn this_process_is_in_the_list() {
        let id = i32::try_from(std::process::id()).unwrap();
        let own = list().into_iter().find(|process| process.id == id).unwrap();
        assert!(own.is_mine && !own.is_dotnet());
    }
}
