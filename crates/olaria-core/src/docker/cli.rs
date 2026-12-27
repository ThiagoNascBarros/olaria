//! The `docker` commands: listing and inspecting containers for the "Contêineres" window, and
//! the `build`/`run`/`exec` lines that start a project in a container.

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde_json::Value;

/// The `docker` program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Docker {
    program: PathBuf,
}

impl Default for Docker {
    fn default() -> Self {
        Self::new("docker")
    }
}

/// Where the debugger folder is mounted inside the container.
pub const DEBUGGER_MOUNT: &str = "/remote_debugger";

/// A line of `docker ps -a`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    /// `running`, `exited`, `created`...
    pub state: String,
    /// "Up 2 minutes", "Exited (0) 3 seconds ago".
    pub status: String,
    pub ports: String,
    /// The compose project, for containers that `docker compose` started.
    pub compose: Option<String>,
}

impl Container {
    pub fn is_running(&self) -> bool {
        self.state == "running"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortMap {
    /// `8080/tcp`.
    pub container: String,
    /// `0.0.0.0:32768`, or nothing if not published.
    pub host: Option<String>,
}

/// What `docker inspect` says, for the tabs of the "Contêineres" window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Details {
    pub environment: Vec<(String, String)>,
    pub labels: Vec<(String, String)>,
    pub ports: Vec<PortMap>,
    /// Source on the host and destination in the container.
    pub mounts: Vec<(String, String)>,
}

impl Details {
    /// `http://localhost:<port>` for the container port, if published.
    pub fn host_url(&self, container_port: u16) -> Option<String> {
        let wanted = format!("{container_port}/tcp");
        let port = self.ports.iter().find(|port| port.container == wanted)?;
        let host = port.host.as_deref()?;
        let number = host.rsplit(':').next()?;
        Some(format!("http://localhost:{number}"))
    }
}

/// An entry of a folder inside a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: String,
}

/// How a project runs in a container: the `base` image with the build output in `/app`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSpec {
    pub image: String,
    pub name: String,
    /// Folder of the built program on the host.
    pub output: PathBuf,
    /// The program file (`Loja.Api.dll`).
    pub program: String,
    pub arguments: Vec<String>,
    pub environment: HashMap<String, String>,
    /// `netcoredbg` folder on the host, for debugging. Then the container only waits.
    pub debugger: Option<PathBuf>,
}

impl RunSpec {
    /// `docker build` of the `base` stage, which is all running from Olaria needs.
    pub fn build_arguments(&self, dockerfile: &Path, context: &Path) -> Vec<String> {
        let path = |path: &Path| path.to_string_lossy().into_owned();
        vec![
            "build".into(),
            "--target".into(),
            "base".into(),
            "-t".into(),
            self.image.clone(),
            "-f".into(),
            path(dockerfile),
            path(context),
        ]
    }

    /// `docker run`, detached, with the ports of the image published on free ports.
    pub fn run_arguments(&self) -> Vec<String> {
        let mut arguments = vec!["run", "-d", "--name", &self.name, "-P"]
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>();
        arguments.extend(["-v".into(), format!("{}:/app:ro", self.output.display())]);
        arguments.extend(["-w".into(), "/app".into()]);
        arguments.extend(["--label".into(), "com.olaria.project=1".into()]);
        let mut environment: Vec<_> = self.environment.iter().collect();
        environment.sort();
        for (name, value) in environment {
            arguments.extend(["-e".into(), format!("{name}={value}")]);
        }
        match &self.debugger {
            Some(debugger) => {
                arguments
                    .extend(["-v".into(), format!("{}:{DEBUGGER_MOUNT}:ro", debugger.display())]);
                arguments.extend(["--entrypoint".into(), "tail".into(), self.image.clone()]);
                arguments.extend(["-f".into(), "/dev/null".into()]);
            }
            None => {
                arguments.extend(["--entrypoint".into(), "dotnet".into(), self.image.clone()]);
                arguments.push(self.program.clone());
                arguments.extend(self.arguments.iter().cloned());
            }
        }
        arguments
    }

    /// The `launch` request for the debugger inside the container.
    pub fn launch_json(&self) -> Value {
        let mut arguments = vec![format!("/app/{}", self.program)];
        arguments.extend(self.arguments.iter().cloned());
        serde_json::json!({
            "name": "Olaria",
            "type": "coreclr",
            "program": "dotnet",
            "args": arguments,
            "cwd": "/app",
            "env": self.environment,
            "stopAtEntry": false,
        })
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// `a=1,b=2` from `docker ps`.
fn split_labels(labels: &str) -> HashMap<&str, &str> {
    labels.split(',').filter_map(|pair| pair.split_once('=')).collect()
}

/// Parses `docker ps -a --format '{{json .}}'`, one object per line.
pub fn parse_containers(output: &str) -> Vec<Container> {
    let mut containers: Vec<Container> = output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .map(|item| {
            let labels = text(&item["Labels"]);
            let compose =
                split_labels(&labels).get("com.docker.compose.project").map(|it| (*it).to_owned());
            Container {
                id: text(&item["ID"]),
                name: text(&item["Names"]),
                image: text(&item["Image"]),
                state: text(&item["State"]),
                status: text(&item["Status"]),
                ports: text(&item["Ports"]),
                compose,
            }
        })
        .collect();
    containers.sort_by(|a, b| (&a.compose, &a.name).cmp(&(&b.compose, &b.name)));
    containers
}

/// Parses `docker inspect <id>`.
pub fn parse_details(output: &str) -> Details {
    let json: Value = serde_json::from_str(output).unwrap_or_default();
    let item = &json[0];
    let mut environment: Vec<_> = item["Config"]["Env"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|pair| match pair.split_once('=') {
            Some((name, value)) => (name.to_owned(), value.to_owned()),
            None => (pair.to_owned(), String::new()),
        })
        .collect();
    environment.sort();
    let mut labels: Vec<_> = item["Config"]["Labels"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| (name.clone(), text(value)))
        .collect();
    labels.sort();
    let mut ports = Vec::new();
    for (port, bindings) in item["NetworkSettings"]["Ports"].as_object().into_iter().flatten() {
        let bindings = bindings.as_array().cloned().unwrap_or_default();
        if bindings.is_empty() {
            ports.push(PortMap { container: port.clone(), host: None });
        }
        for binding in bindings {
            let address = text(&binding["HostIp"]);
            let host = format!(
                "{}:{}",
                if address.is_empty() { "0.0.0.0" } else { &address },
                text(&binding["HostPort"])
            );
            // IPv6 repeats the IPv4 binding.
            if !address.contains(':') {
                ports.push(PortMap { container: port.clone(), host: Some(host) });
            }
        }
    }
    ports.sort_by(|a, b| a.container.cmp(&b.container));
    let mounts = item["Mounts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|mount| (text(&mount["Source"]), text(&mount["Destination"])))
        .collect();
    Details { environment, labels, ports, mounts }
}

/// Parses `ls -lA --time-style=long-iso`: folders first, then files, by name.
pub fn parse_listing(output: &str) -> Vec<FileEntry> {
    let mut entries: Vec<FileEntry> = output
        .lines()
        .filter(|line| !line.starts_with("total"))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let mode = parts.next()?;
            let size = parts.nth(3)?.parse().unwrap_or(0);
            let modified = format!("{} {}", parts.next()?, parts.next()?);
            let rest: Vec<_> = parts.collect();
            let name = rest.join(" ");
            let name = name.split(" -> ").next().unwrap_or_default().to_owned();
            let is_dir = mode.starts_with('d');
            Some(FileEntry { name, is_dir, size: if is_dir { 0 } else { size }, modified })
        })
        .collect();
    entries.sort_by(|a, b| (!a.is_dir, &a.name).cmp(&(!b.is_dir, &b.name)));
    entries
}

impl Docker {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self { program: program.into() }
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.stdin(Stdio::null());
        command
    }

    /// Runs and returns what it wrote; an error carries what it wrote on stderr.
    pub fn capture(&self, arguments: &[&str]) -> io::Result<String> {
        let output =
            self.command().args(arguments).output().map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => {
                    io::Error::other("o Docker não foi encontrado: instale o Docker Engine")
                }
                _ => error,
            })?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(io::Error::other(match message.is_empty() {
            true => format!("docker {} falhou", arguments.first().unwrap_or(&"")),
            false => message,
        }))
    }

    pub fn containers(&self) -> io::Result<Vec<Container>> {
        Ok(parse_containers(&self.capture(&[
            "ps",
            "-a",
            "--no-trunc",
            "--format",
            "{{json .}}",
        ])?))
    }

    pub fn details(&self, id: &str) -> io::Result<Details> {
        Ok(parse_details(&self.capture(&["inspect", id])?))
    }

    /// The last lines the program wrote, both outputs together.
    pub fn logs(&self, id: &str) -> io::Result<String> {
        let output = self.command().args(["logs", "--tail", "1000", id]).output()?;
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        match output.status.success() {
            true => Ok(text),
            false => Err(io::Error::other(text.trim().to_owned())),
        }
    }

    pub fn files(&self, id: &str, folder: &str) -> io::Result<Vec<FileEntry>> {
        let output = self.capture(&["exec", id, "ls", "-lA", "--time-style=long-iso", folder])?;
        Ok(parse_listing(&output))
    }

    /// `start`, `stop`, `restart`; `rm` removes even a running one.
    pub fn act(&self, verb: &str, id: &str) -> io::Result<()> {
        match verb {
            "rm" => self.capture(&["rm", "-f", id]),
            _ => self.capture(&[verb, id]),
        }
        .map(drop)
    }

    /// The command that talks to the debugger inside the container.
    pub fn debugger_command(&self, container: &str) -> Command {
        let mut command = Command::new(&self.program);
        command.args([
            "exec",
            "-i",
            container,
            &format!("{DEBUGGER_MOUNT}/netcoredbg"),
            "--interpreter=vscode",
        ]);
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_containers_and_their_details() {
        let ps = concat!(
            r#"{"ID":"b2","Names":"loja.api","Image":"loja.api:dev","State":"running","Status":"Up 3 minutes","Ports":"0.0.0.0:32768->8080/tcp","Labels":"com.olaria.project=1"}"#,
            "\n",
            r#"{"ID":"a1","Names":"db-1","Image":"postgres","State":"exited","Status":"Exited (0) 1 hour ago","Ports":"","Labels":"com.docker.compose.project=loja,x=y"}"#,
            "\n"
        );
        let containers = parse_containers(ps);
        assert_eq!(containers[0].name, "loja.api");
        assert!(containers[0].is_running());
        assert_eq!(containers[1].compose.as_deref(), Some("loja"));

        let inspect = r#"[{"Config":{"Env":["PATH=/usr/bin","ASPNETCORE_HTTP_PORTS=8080"],"Labels":{"com.olaria.project":"1"}},
            "NetworkSettings":{"Ports":{"8080/tcp":[{"HostIp":"0.0.0.0","HostPort":"32768"},{"HostIp":"::","HostPort":"32768"}],"8081/tcp":null}},
            "Mounts":[{"Source":"/s/bin/Debug/net10.0","Destination":"/app"}]}]"#;
        let details = parse_details(inspect);
        assert_eq!(details.environment[0], ("ASPNETCORE_HTTP_PORTS".into(), "8080".into()));
        assert_eq!(details.ports.len(), 2);
        assert_eq!(details.ports[1], PortMap { container: "8081/tcp".into(), host: None });
        assert_eq!(details.host_url(8080).as_deref(), Some("http://localhost:32768"));
        assert_eq!(details.mounts, [("/s/bin/Debug/net10.0".into(), "/app".into())]);
    }

    #[test]
    fn lists_folders_first() {
        let output = "total 8\n-rw-r--r-- 1 root root 1200 2026-12-27 10:00 Loja.Api.dll\ndrwxr-xr-x 2 root root 4096 2026-12-27 09:00 runtimes\nlrwxrwxrwx 1 root root 7 2026-12-27 09:00 meu link -> x\n";
        let entries = parse_listing(output);
        assert_eq!(
            entries[0],
            FileEntry {
                name: "runtimes".into(),
                is_dir: true,
                size: 0,
                modified: "2026-12-27 09:00".into()
            }
        );
        assert_eq!(entries[1].name, "Loja.Api.dll");
        assert_eq!(entries[1].size, 1200);
        assert_eq!(entries[2].name, "meu link");
    }

    #[test]
    fn runs_the_build_output_on_the_base_image() {
        let spec = RunSpec {
            image: "loja.api:dev".into(),
            name: "loja.api".into(),
            output: "/s/bin/Debug/net10.0".into(),
            program: "Loja.Api.dll".into(),
            arguments: vec!["--modo".into()],
            environment: HashMap::from([("ASPNETCORE_HTTP_PORTS".into(), "8080".into())]),
            debugger: None,
        };
        assert_eq!(
            spec.build_arguments(Path::new("/s/Loja.Api/Dockerfile"), Path::new("/s")).join(" "),
            "build --target base -t loja.api:dev -f /s/Loja.Api/Dockerfile /s"
        );
        assert_eq!(
            spec.run_arguments().join(" "),
            "run -d --name loja.api -P -v /s/bin/Debug/net10.0:/app:ro -w /app --label com.olaria.project=1 -e ASPNETCORE_HTTP_PORTS=8080 --entrypoint dotnet loja.api:dev Loja.Api.dll --modo"
        );
        let debugging = RunSpec { debugger: Some("/t/netcoredbg".into()), ..spec };
        assert!(debugging.run_arguments().join(" ").ends_with(
            "-v /t/netcoredbg:/remote_debugger:ro --entrypoint tail loja.api:dev -f /dev/null"
        ));
        assert_eq!(debugging.launch_json()["args"][0], "/app/Loja.Api.dll");
    }
}
