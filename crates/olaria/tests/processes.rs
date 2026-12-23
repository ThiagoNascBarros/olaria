//! Attaching to running programs and debugging several at once (OLARIA-052).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{
    fs,
    path::Path,
    process::{Child, Command, Stdio},
};

use common::Ui;
use olaria::{
    actions::{AttachToProcess, Build, DetachAll, ReattachToProcess},
    integrations::debugger::{Debugger, SessionId},
    views::editor::EditorView,
};
use olaria_core::{
    config::session::{StartupAction, StartupMode, StartupProject},
    dotnet::Dotnet,
};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net10.0</TargetFramework>
    <ImplicitUsings>enable</ImplicitUsings>
  </PropertyGroup>
</Project>
"#;

const API: &str = r#"using System.Diagnostics;
var pedidos = 0;
while (true)
{
    pedidos = Receber(pedidos);
    Thread.Sleep(100);
}

static int Receber(int pedidos)
{
    var recebidos = pedidos + 1;
    Debug.WriteLine($"pedido {recebidos} recebido");
    return recebidos;
}
"#;

const WORKER: &str = r#"using System.Diagnostics;
var fila = 100;
while (true)
{
    fila = Processar(fila);
    Thread.Sleep(100);
}

static int Processar(int fila)
{
    var restantes = fila - 1;
    Debug.WriteLine($"fila com {restantes}");
    return restantes;
}
"#;

/// A program started outside Olaria, which does not outlive the test.
struct Running(Child);

impl Running {
    fn start(program: &Path) -> Self {
        Self(Command::new(program).stdout(Stdio::null()).spawn().unwrap())
    }

    fn is_alive(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

impl Ui {
    fn open_services() -> Self {
        let mut ui = Self::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
        for (name, program) in [("Api", API), ("Worker", WORKER)] {
            let folder = ui.home.join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(format!("{name}.csproj")), PROJECT).unwrap();
            fs::write(folder.join(format!("{name}Program.cs")), program).unwrap();
        }
        let solution = ui.home.join("Loja.slnx");
        let projects = r#"<Solution><Project Path="Api/Api.csproj" /><Project Path="Worker/Worker.csproj" /></Solution>"#;
        fs::write(&solution, projects).unwrap();
        ui.open_solution(solution);
        ui
    }

    fn editor<R>(&mut self, read: impl FnOnce(&EditorView, &gpui_kit::App) -> R) -> R {
        let workspace = self.workspace.clone();
        self.with(|_, cx| read(workspace.read(cx).editor().unwrap().read(cx), cx))
    }

    fn debugger<R>(&mut self, read: impl FnOnce(&Debugger) -> R) -> R {
        self.editor(|editor, cx| read(editor.debugger().read(cx)))
    }

    /// A breakpoint on this line, 1-based, without opening the file.
    fn add_breakpoint(&mut self, file: &str, line: usize) {
        let path = self.home.join(file);
        let debugger = self.editor(|editor, _| editor.debugger().clone());
        self.with(|_, cx| {
            debugger.update(cx, |debugger, cx| debugger.toggle_breakpoint(&path, line - 1, cx));
        });
    }

    /// Program in the panels, where it is stopped and the names of its variables.
    fn place(&mut self) -> Option<(String, u32)> {
        self.debugger(|debugger| {
            let stopped = debugger.stopped()?;
            let line = stopped.frames.get(stopped.frame)?.source.as_ref()?.1 + 1;
            Some((debugger.session()?.name.to_string(), line))
        })
    }

    fn sessions(&mut self) -> Vec<(SessionId, String, bool)> {
        self.debugger(|debugger| {
            let sessions = debugger.sessions().iter();
            sessions
                .map(|session| (session.id, session.name.to_string(), session.is_stopped()))
                .collect()
        })
    }

    fn has_local(&mut self, name: &str) -> bool {
        self.debugger(|debugger| debugger.locals().iter().any(|row| row.path == name))
    }

    fn choose_process(&mut self, name: &str) {
        let label = self.debugger(|debugger| {
            let session = debugger.sessions().iter().find(|session| session.name == name).unwrap();
            let state = if session.is_stopped() { "Parado" } else { "Em execução" };
            format!("[{}] {name} ({state})", session.process.unwrap())
        });
        self.click("Processo");
        self.click(&label);
    }
}

#[test]
#[ignore = "baixa o netcoredbg e usa o SDK do .NET"]
fn attaches_lets_go_and_attaches_again() {
    let mut ui = Ui::open_services();
    ui.act(Build);
    ui.wait_until("a compilação começar", Ui::is_building);
    ui.wait_until("a compilação terminar", |ui| !ui.is_building());
    let program = ui.home.join("Api/bin/Debug/net10.0/Api");
    let mut running = Running::start(&program);
    ui.add_breakpoint("Api/ApiProgram.cs", 11);

    ui.act(AttachToProcess);
    ui.wait_until("o processo aparecer", |ui| ui.shows("Processo Api"));
    // The filter has the focus.
    ui.type_text("api");
    ui.settle();
    ui.shot("530-anexar-ao-processo");
    ui.press("enter");
    ui.wait_until("parar no ponto", |ui| ui.place() == Some(("Api".into(), 11)));
    ui.wait_until("as variáveis chegarem", |ui| ui.has_local("pedidos"));

    // Letting go of a stopped program puts it back to work.
    ui.act(DetachAll);
    assert!(!ui.debugger(Debugger::is_active));
    ui.settle();
    assert!(running.is_alive());
    ui.act(ReattachToProcess);
    ui.wait_until("parar de novo", |ui| ui.place() == Some(("Api".into(), 11)));

    // "Parar" also only lets go, as the program was not started by Olaria.
    ui.press("shift-f5");
    assert!(!ui.debugger(Debugger::is_active));
    assert!(running.is_alive());
    drop(running);

    // Started again, it has another ID.
    let mut running = Running::start(&program);
    ui.act(ReattachToProcess);
    ui.wait_until("parar no processo novo", |ui| ui.place() == Some(("Api".into(), 11)));
    ui.act(DetachAll);
    assert!(running.is_alive());
}

#[test]
#[ignore = "baixa o netcoredbg e usa o SDK do .NET"]
fn debugs_two_projects_together() {
    let mut ui = Ui::open_services();
    let several = ["Api/Api.csproj", "Worker/Worker.csproj"]
        .map(|file| StartupProject { project: ui.home.join(file), action: StartupAction::Start });
    let editor = ui.with({
        let workspace = ui.workspace.clone();
        move |_, cx| workspace.read(cx).editor().unwrap().clone()
    });
    ui.with(|_, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_startup_mode(StartupMode::Multiple, None, several.to_vec(), cx);
        });
    });
    ui.add_breakpoint("Api/ApiProgram.cs", 13);
    ui.add_breakpoint("Worker/WorkerProgram.cs", 13);

    ui.press("f5");
    ui.wait_until("os dois pararem", |ui| {
        ui.sessions().iter().filter(|(_, _, is_stopped)| *is_stopped).count() == 2
    });
    let first = ui.place().unwrap().0;
    let (first, second, own, other) = match first.as_str() {
        "Api" => ("Api", "Worker", "pedidos", "fila"),
        _ => ("Worker", "Api", "fila", "pedidos"),
    };
    ui.wait_until("as variáveis do primeiro", |ui| ui.has_local(own));

    // Another process: its code and its variables.
    ui.choose_process(second);
    ui.wait_until("as variáveis do outro", |ui| ui.has_local(other));
    assert!(!ui.has_local(own));
    assert_eq!(ui.place(), Some((second.into(), 13)));
    ui.shot("531-dois-processos");

    // Continuing one shows the other, which is still waiting.
    ui.press("f5");
    assert_eq!(ui.place(), Some((first.into(), 13)));
    ui.wait_until("os dois escreverem", |ui| {
        let output = ui.output();
        ["[Api] pedido 1 recebido", "[Worker] fila com 99"].iter().all(|it| output.contains(it))
    });
    ui.with(|window, cx| editor.update(cx, |editor, cx| editor.show_output(window, cx)));
    ui.settle();
    ui.shot("532-saida-com-prefixo");

    // Without the breakpoints both run, and "Interromper tudo" stops both.
    ui.add_breakpoint("Api/ApiProgram.cs", 13);
    ui.add_breakpoint("Worker/WorkerProgram.cs", 13);
    ui.wait_until("os dois andarem", |ui| {
        if ui.place().is_some() {
            ui.press("f5");
        }
        ui.sessions().iter().all(|(_, _, is_stopped)| !is_stopped)
    });
    ui.press("ctrl-alt-pause");
    ui.wait_until("os dois pararem", |ui| {
        ui.sessions().iter().all(|(_, _, is_stopped)| *is_stopped)
    });

    // Ending one leaves the other in the debugger.
    let current = ui.debugger(|debugger| debugger.session().unwrap().name.to_string());
    ui.click("Encerrar só este processo");
    let left: Vec<_> = ui.sessions().into_iter().map(|(_, name, _)| name).collect();
    assert_eq!(left.len(), 1);
    assert_ne!(left[0], current);
    assert!(ui.shows("Parar"));
    ui.press("shift-f5");
    assert!(!ui.debugger(Debugger::is_active));
    ui.settle();
    assert!(!ui.shows("Parar"));
}
