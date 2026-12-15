//! Compilar, executar e instalar pacotes com o SDK de verdade.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf, process::Command};

use common::Ui;
use gpui_kit::{Action, test::TestWindowExt as _};
use olaria::actions::{ManagePackages, NewTerminal, ShowProblems};
use olaria_core::dotnet::Dotnet;

const PROGRAM: &str = "Console.Write(\"Nome? \");\nvar nome = Console.ReadLine();\n\
                       Console.WriteLine($\"Olá, {nome}!\");\nConsole.ReadLine();\n";

fn open_console() -> (Ui, PathBuf) {
    let mut ui = Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
    let folder = ui.home.join("Loja");
    let created = Command::new("dotnet")
        .args(["new", "console", "-n", "Loja", "-o"])
        .arg(&folder)
        .output()
        .unwrap();
    assert!(created.status.success(), "{created:?}");
    fs::write(folder.join("Program.cs"), PROGRAM).unwrap();
    let workspace = ui.workspace.clone();
    let project = folder.join("Loja.csproj");
    ui.with(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_solution(project, window, cx));
    });
    ui.settle();
    ui.double_click("Program.cs");
    (ui, folder)
}

impl Ui {
    fn act(&mut self, action: impl Action) {
        self.with(|window, cx| window.dispatch_action(Box::new(action), cx));
        self.settle();
    }

    fn terminal(&mut self) -> String {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).terminal_text(cx))
    }

    fn errors(&mut self) -> Vec<String> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).problem_codes(cx))
    }
}

#[test]
fn terminal_runs_the_shell_and_closes() {
    let mut ui = Ui::new();
    fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
    let workspace = ui.workspace.clone();
    let project = ui.home.join("Loja.csproj");
    ui.with(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_solution(project, window, cx));
    });
    ui.settle();

    ui.act(NewTerminal);
    ui.wait_until("o shell abrir", |ui| !ui.terminal().trim().is_empty());
    for letter in "echo $((6*7))x".chars() {
        ui.with(|window, cx| window.input(&letter.to_string(), cx));
    }
    ui.press("enter");
    ui.wait_until("o comando responder", |ui| ui.terminal().contains("42x"));
    ui.shot("30-terminal");
    ui.click("Fechar terminal Terminal");
    assert_eq!(ui.terminal(), "");
}

#[test]
#[ignore = "usa o SDK do .NET"]
fn builds_shows_errors_and_runs_with_input() {
    let (mut ui, folder) = open_console();

    ui.press("ctrl-home");
    ui.with(|window, cx| window.input("int x = \"a\";\n", cx));
    ui.press("ctrl-shift-b");
    ui.wait_until("o erro da compilação", |ui| ui.errors().contains(&"CS0029".to_owned()));
    // Compilar salva antes.
    assert!(fs::read_to_string(folder.join("Program.cs")).unwrap().starts_with("int x"));
    ui.act(ShowProblems);
    ui.shot("31-erro-de-compilacao");

    // Apaga a linha com o erro.
    ui.double_click("Program.cs");
    ui.press("ctrl-home");
    ui.press("shift-down");
    ui.press("delete");
    ui.wait_until("a compilação anterior acabar", |ui| !ui.shows("Parar"));
    ui.press("f5");
    ui.wait_until("o programa pedir o nome", |ui| ui.terminal().contains("Nome?"));
    for letter in "Zé".chars() {
        ui.with(|window, cx| window.input(&letter.to_string(), cx));
    }
    ui.press("enter");
    ui.wait_until("o programa responder", |ui| ui.terminal().contains("Olá, Zé!"));
    ui.shot("32-executando");
    assert!(ui.shows("Parar"));
    ui.click("Parar");
    assert!(!ui.shows("Parar"));
}

#[test]
#[ignore = "usa o SDK do .NET e o nuget.org"]
fn installs_and_removes_a_package() {
    let (mut ui, folder) = open_console();
    let project = || fs::read_to_string(folder.join("Loja.csproj")).unwrap();

    ui.act(ManagePackages);
    ui.fill("package-query", "Humanizer.Core");
    ui.wait_until("a busca responder", |ui| ui.shows("Instalar Humanizer.Core"));
    ui.shot("33-nuget");
    ui.click("Instalar Humanizer.Core");
    ui.wait_until("instalar", |_| project().contains("Humanizer.Core"));
    ui.wait_until("o botão voltar", |ui| !ui.shows("Instalar Humanizer.Core"));
    ui.with(|window, cx| window.click("installed", cx));
    ui.wait_until("listar o instalado", |ui| ui.shows("Remover Humanizer.Core"));
    ui.shot("34-instalados");
    ui.click("Remover Humanizer.Core");
    ui.wait_until("remover", |_| !project().contains("Humanizer.Core"));
}
