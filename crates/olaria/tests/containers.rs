//! Docker (OLARIA-070): "Adicionar › Suporte ao Docker", the "Contêineres" window and running
//! and debugging a web project in a container.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, os::unix::fs::PermissionsExt as _, path::PathBuf, process::Command};

use common::Ui;
use olaria::{
    actions::{Debug, Run, ShowContainers, Stop},
    views::editor::{ContainerTab, ContainersPanel, EditorView, OutputSource},
};
use olaria_core::{
    docker::{Docker, files::PROFILE},
    dotnet::{csproj::launch::read_profiles, toolchain::Dotnet},
};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
</Project>
"#;

const LAUNCH: &str = r#"{
  "profiles": {
    "http": {
      "commandName": "Project",
      "applicationUrl": "http://localhost:5080"
    }
  }
}
"#;

/// Answers like `docker` for two containers and writes each command to `docker.log`.
const FAKE_DOCKER: &str = r#"#!/bin/sh
echo "$@" >> "$(dirname "$0")/docker.log"
case "$1" in
  ps)
    echo '{"ID":"c0ffee1","Names":"loja.api","Image":"loja.api:dev","State":"running","Status":"Up 4 minutes","Ports":"0.0.0.0:32768->8080/tcp","Labels":"com.olaria.project=1"}'
    echo '{"ID":"bead2","Names":"loja-db-1","Image":"postgres:17","State":"exited","Status":"Exited (0) 2 hours ago","Ports":"","Labels":"com.docker.compose.project=loja"}'
    ;;
  inspect)
    cat <<'JSON'
[{"Config":{"Env":["PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin","ASPNETCORE_HTTP_PORTS=8080","ASPNETCORE_ENVIRONMENT=Development","DOTNET_RUNNING_IN_CONTAINER=true"],
"Labels":{"com.olaria.project":"1","org.opencontainers.image.version":"10.0"}},
"NetworkSettings":{"Ports":{"8080/tcp":[{"HostIp":"0.0.0.0","HostPort":"32768"}],"8081/tcp":null}},
"Mounts":[{"Source":"/home/ze/Loja.Api/bin/Debug/net10.0","Destination":"/app"},{"Source":"/home/ze/.local/share/olaria/tools/netcoredbg","Destination":"/remote_debugger"}]}]
JSON
    ;;
  logs)
    echo 'info: Microsoft.Hosting.Lifetime[14]'
    echo '      Now listening on: http://[::]:8080'
    echo 'info: Microsoft.Hosting.Lifetime[0]'
    echo '      Application started. Press Ctrl+C to shut down.'
    ;;
  exec)
    echo 'total 12'
    echo 'drwxr-xr-x 2 root root 4096 2026-12-27 10:02 runtimes'
    echo '-rw-r--r-- 1 root root 9216 2026-12-27 10:02 Loja.Api.dll'
    echo '-rw-r--r-- 1 root root  127 2026-12-27 10:02 appsettings.json'
    ;;
  *) echo c0ffee1 ;;
esac
"#;

impl Ui {
    fn containers<R>(&mut self, read: impl FnOnce(&ContainersPanel) -> R) -> Option<R> {
        self.read_editor(|editor, cx| editor.containers_panel().map(|panel| read(panel.read(cx))))
    }

    fn active_text(&mut self) -> String {
        self.read_editor(|editor, cx| {
            editor.active().map(|panel| panel.read(cx).text(cx).to_string()).unwrap_or_default()
        })
    }

    fn container_output(&mut self) -> String {
        self.read_editor(|editor: &EditorView, cx| {
            editor.output().read(cx).text_of(OutputSource::Containers)
        })
    }

    fn use_fake_docker(&mut self) -> PathBuf {
        let program = self.home.join("docker-falso/docker");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, FAKE_DOCKER).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let workspace = self.workspace.clone();
        let docker = Docker::new(&program);
        self.with(|_, cx| workspace.update(cx, |workspace, _| workspace.set_docker(docker)));
        program.with_file_name("docker.log")
    }
}

fn web_project(ui: &mut Ui) -> PathBuf {
    let folder = ui.home.join("Loja/Loja.Api");
    fs::create_dir_all(folder.join("Properties")).unwrap();
    fs::write(folder.join("Loja.Api.csproj"), PROJECT).unwrap();
    fs::write(folder.join("Program.cs"), "var app = WebApplication.Create(args);\napp.Run();\n")
        .unwrap();
    fs::write(folder.join("Properties/launchSettings.json"), LAUNCH).unwrap();
    folder.join("Loja.Api.csproj")
}

#[test]
fn docker_support_adds_the_files_and_the_container_profile() {
    let mut ui = Ui::new();
    let project = web_project(&mut ui);
    ui.open_solution(project.clone());
    ui.right_click("Loja.Api");
    ui.hover("Adicionar");
    ui.shot("660-adicionar-suporte-ao-docker");
    ui.click("Suporte ao Docker");
    ui.wait_until("o Dockerfile abrir", |ui| ui.active_text().contains("AS base"));
    let folder = project.parent().unwrap();
    let dockerfile = fs::read_to_string(folder.join("Dockerfile")).unwrap();
    assert!(dockerfile.contains("FROM mcr.microsoft.com/dotnet/aspnet:10.0 AS base"));
    assert!(dockerfile.contains("COPY [\"Loja.Api.csproj\", \".\"]"), "{dockerfile}");
    assert!(folder.join(".dockerignore").exists());
    assert!(
        fs::read_to_string(&project)
            .unwrap()
            .contains("<DockerDefaultTargetOS>Linux</DockerDefaultTargetOS>")
    );
    let profiles = read_profiles(&project).unwrap();
    assert!(profiles.iter().any(|it| it.name == PROFILE && it.command_name == "Docker"));
    assert!(ui.container_output().contains("Criado:"));
    ui.wait_until("o perfil aparecer na barra", |ui| ui.shows("Perfil de execução"));
    ui.shot("661-dockerfile");

    ui.right_click("Loja.Api");
    ui.hover("Adicionar");
    ui.click("Suporte do Orquestrador de Contêineres");
    ui.wait_until("o compose abrir", |ui| ui.active_text().contains("services:"));
    let compose = fs::read_to_string(folder.join("docker-compose.yml")).unwrap();
    assert!(compose.contains("  loja.api:\n"), "{compose}");
}

#[test]
fn the_containers_window_shows_environment_ports_logs_and_files() {
    let mut ui = Ui::new();
    let project = web_project(&mut ui);
    ui.open_solution(project);
    let log = ui.use_fake_docker();
    ui.act(ShowContainers);
    ui.wait_until("os contêineres aparecerem", |ui| {
        ui.containers(|it| it.containers().len()) == Some(2)
    });
    ui.wait_until("o ambiente chegar", |ui| {
        ui.containers(|it| it.details().map(|it| it.environment.len())).flatten() == Some(4)
    });
    assert_eq!(
        ui.containers(|it| it.selected().map(|it| it.name.clone())).flatten().as_deref(),
        Some("loja.api")
    );
    ui.shot("662-conteineres-ambiente");

    ui.click("Guia Portas");
    ui.settle();
    assert_eq!(ui.containers(ContainersPanel::tab), Some(ContainerTab::Ports));
    assert!(ui.shows("Guia Portas"));
    ui.shot("663-conteineres-portas");

    ui.click("Guia Logs");
    ui.wait_until("os logs chegarem", |ui| {
        ui.containers(|it| it.logs().contains("Now listening on")).unwrap_or(false)
    });
    ui.shot("664-conteineres-logs");

    ui.click("Guia Arquivos");
    ui.wait_until("os arquivos chegarem", |ui| ui.containers(|it| it.files().1.len()) == Some(3));
    assert_eq!(ui.containers(|it| it.files().1[0].name.clone()).as_deref(), Some("runtimes"));
    ui.shot("665-conteineres-arquivos");
    ui.double_click("Arquivo runtimes");
    ui.wait_until("entrar na pasta", |_| {
        fs::read_to_string(&log).unwrap().contains("/app/runtimes")
    });

    ui.click("Parar contêiner");
    ui.wait_until("parar o contêiner", |_| {
        fs::read_to_string(&log).unwrap().contains("stop c0ffee1")
    });
    ui.click("loja-db-1");
    ui.wait_until("selecionar o outro", |ui| {
        ui.containers(|it| it.selected().map(|it| it.name.clone())).flatten().as_deref()
            == Some("loja-db-1")
    });
    ui.click("Iniciar contêiner");
    ui.wait_until("iniciar o contêiner", |_| {
        fs::read_to_string(&log).unwrap().contains("start bead2")
    });
}

const MINIMAL_API: &str = r#"var builder = WebApplication.CreateBuilder(args);
var app = builder.Build();

app.MapGet("/", () =>
{
    var resposta = "Olá do contêiner";
    return resposta;
});

app.Run();
"#;

fn get(url: &str) -> Option<String> {
    let output = Command::new("curl").args(["-s", "--max-time", "2", url]).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn host_url(name: &str) -> Option<String> {
    Docker::default().details(name).ok()?.host_url(8080)
}

fn real_web_project(ui: &mut Ui) -> PathBuf {
    let root = ui.home.join("Loja");
    fs::create_dir_all(&root).unwrap();
    let done = Command::new("dotnet")
        .args(["new", "web", "-o", "Loja.Api", "-n", "Loja.Api"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    fs::write(root.join("Loja.Api/Program.cs"), MINIMAL_API).unwrap();
    // The image is aspnet:10.0 whatever SDK made the project (the CI has newer previews).
    let csproj = root.join("Loja.Api/Loja.Api.csproj");
    let text = fs::read_to_string(&csproj).unwrap();
    let start = text.find("<TargetFramework>").unwrap();
    let end = text.find("</TargetFramework>").unwrap();
    let pinned = format!("{}<TargetFramework>net10.0{}", &text[..start], &text[end..]);
    fs::write(&csproj, pinned).unwrap();
    root.join("Loja.Api/Loja.Api.csproj")
}

fn choose_container_profile(ui: &mut Ui) {
    ui.right_click("Loja.Api");
    ui.hover("Adicionar");
    ui.click("Suporte ao Docker");
    ui.wait_until("o perfil aparecer na barra", |ui| ui.shows("Perfil de execução"));
    ui.click("Perfil de execução");
    ui.click(PROFILE);
    ui.settle();
}

fn remove(name: &str) {
    Command::new("docker").args(["rm", "-f", name]).output().ok();
}

#[test]
#[ignore = "usa o Docker, o SDK do .NET e baixa a imagem aspnet:10.0"]
fn runs_and_debugs_the_project_in_a_container() {
    remove("loja.api");
    let mut ui = Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
    let project = real_web_project(&mut ui);
    ui.open_solution(project.clone());
    choose_container_profile(&mut ui);

    // Without the debugger: the program answers on the published port.
    ui.act(Run);
    ui.wait_seconds(600, "o contêiner responder", |ui| {
        let output = ui.container_output();
        assert!(!output.contains("Erro:"), "{output}");
        // A program that does not start stops the container: say why.
        let docker = Docker::default();
        let containers = docker.containers().unwrap_or_default();
        let stopped = containers.iter().find(|it| it.name == "loja.api" && !it.is_running());
        if let Some(stopped) = stopped {
            let logs = docker.logs("loja.api").unwrap_or_default();
            panic!("{output}\n{}\n{logs}", stopped.status);
        }
        host_url("loja.api")
            .and_then(|url| get(&url))
            .is_some_and(|it| it.contains("Olá do contêiner"))
    });
    ui.act(ShowContainers);
    ui.wait_until("o contêiner aparecer", |ui| {
        ui.containers(|it| {
            it.containers().iter().any(|it| it.name == "loja.api" && it.is_running())
        })
        .unwrap_or(false)
    });
    ui.click("loja.api");
    ui.click("Guia Portas");
    ui.wait_until("as portas chegarem", |ui| {
        ui.containers(|it| it.details().is_some_and(|it| it.host_url(8080).is_some()))
            .unwrap_or(false)
    });
    ui.shot("666-executando-no-conteiner");
    ui.act(Stop);
    ui.wait_seconds(30, "o contêiner sair", |_| host_url("loja.api").is_none());

    // With the debugger: the breakpoint in the lambda stops the request.
    let program = project.with_file_name("Program.cs");
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |_, cx| cx.emit(olaria::views::editor::EditorEvent::OpenFile(program)));
    });
    ui.wait_until("abrir o Program.cs", |ui| ui.active_text().contains("Olá do contêiner"));
    ui.press("ctrl-home");
    for _ in 1..6 {
        ui.press("down");
    }
    ui.press("f9");
    ui.act(Debug);
    ui.wait_seconds(300, "o contêiner subir com o depurador", |_| host_url("loja.api").is_some());
    let url = host_url("loja.api").unwrap();
    let waiting = std::thread::spawn(move || {
        for _ in 0..120 {
            if get(&url).is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
    ui.wait_seconds(120, "parar no ponto de interrupção", |ui| {
        ui.read_editor(|editor, cx| {
            let debugger = editor.debugger().read(cx);
            debugger.stopped().is_some_and(|stopped| {
                stopped
                    .frames
                    .get(stopped.frame)
                    .and_then(|frame| frame.source.as_ref())
                    .is_some_and(|source| source.1 + 1 == 6)
            })
        })
    });
    ui.shot("667-depurando-no-conteiner");
    ui.press("f5");
    waiting.join().unwrap();
    ui.press("shift-f5");
    ui.wait_until("encerrar", |ui| {
        !ui.read_editor(|editor, cx| editor.debugger().read(cx).is_active())
    });
    ui.wait_seconds(30, "o contêiner sair", |_| host_url("loja.api").is_none());
}
