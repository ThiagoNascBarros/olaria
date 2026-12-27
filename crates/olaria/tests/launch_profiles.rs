//! "Perfis de Inicialização" and "Gerenciar Segredos do Usuário" (OLARIA-066).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf};

use common::Ui;
use olaria::{actions::ShowLaunchProfiles, views::editor::LaunchProfilesPanel};

const SETTINGS: &str = r#"{
  "$schema": "https://json.schemastore.org/launchsettings.json",
  "profiles": {
    "http": {
      "commandName": "Project",
      "dotnetRunMessages": true,
      "launchBrowser": true,
      "applicationUrl": "http://localhost:5080",
      "environmentVariables": {
        "ASPNETCORE_ENVIRONMENT": "Development"
      }
    }
  }
}
"#;

impl Ui {
    fn web_project(&mut self) -> PathBuf {
        let folder = self.home.join("Loja.Api");
        fs::create_dir_all(folder.join("Properties")).unwrap();
        let project = folder.join("Loja.Api.csproj");
        let text = "<Project Sdk=\"Microsoft.NET.Sdk.Web\">\n  <PropertyGroup>\n    \
                    <TargetFramework>net10.0</TargetFramework>\n  </PropertyGroup>\n</Project>\n";
        fs::write(&project, text).unwrap();
        fs::write(folder.join("Properties/launchSettings.json"), SETTINGS).unwrap();
        fs::write(folder.join("Program.cs"), "var app = WebApplication.Create();\n").unwrap();
        self.open_solution(project.clone());
        project
    }

    fn screen<R>(&mut self, read: impl FnOnce(&LaunchProfilesPanel) -> R) -> R {
        self.read_editor(|editor, cx| read(editor.launch_profile_screens()[0].read(cx)))
    }

    fn settings(&self, project: &std::path::Path) -> String {
        fs::read_to_string(project.parent().unwrap().join("Properties/launchSettings.json"))
            .unwrap()
    }
}

#[test]
fn edits_profiles_on_a_screen_and_keeps_the_json_in_step() {
    let mut ui = Ui::new();
    let project = ui.web_project();
    ui.click("Depurar");
    assert!(ui.shows("Propriedades de Depuração de Loja.Api"));
    ui.click("Propriedades de Depuração de Loja.Api");
    ui.wait_until("os perfis aparecerem", |ui| ui.screen(|screen| screen.profiles().len()) == 1);

    ui.fill("launch-Argumentos da linha de comando", "--seed --porta 5080");
    ui.press("enter");
    ui.wait_until("os argumentos serem gravados", |ui| {
        ui.settings(&project).contains("\"commandLineArgs\": \"--seed --porta 5080\"")
    });
    // Keys Olaria does not know stay.
    assert!(ui.settings(&project).contains("\"dotnetRunMessages\": true"));

    ui.click("Adicionar variável");
    ui.type_text("ConnectionStrings__Loja");
    ui.press("tab");
    ui.type_text("Data Source=loja.db");
    ui.press("enter");
    ui.wait_until("a variável ser gravada", |ui| {
        ui.settings(&project).contains("\"ConnectionStrings__Loja\": \"Data Source=loja.db\"")
    });
    ui.click("Iniciar navegador");
    ui.wait_until("o navegador ser desligado", |ui| {
        !ui.settings(&project).contains("launchBrowser")
    });
    ui.shot("620-perfis-de-inicializacao");

    // A new profile has its name typed in the list, without a dialog.
    ui.click("Novo perfil");
    ui.click("Executável");
    ui.press("ctrl-a");
    ui.type_text("Ferramenta");
    ui.press("enter");
    ui.wait_until("o perfil novo ser gravado", |ui| {
        ui.settings(&project).contains("\"Ferramenta\": {")
    });
    assert!(ui.settings(&project).contains("\"commandName\": \"Executable\""));
    ui.fill("launch-Executável", "/usr/bin/env");
    ui.press("enter");
    ui.wait_until("o executável ser gravado", |ui| {
        ui.settings(&project).contains("\"executablePath\": \"/usr/bin/env\"")
    });
    ui.shot("621-perfil-executavel");

    // Saving the JSON in the editor shows on the screen.
    let changed = ui.settings(&project).replace("--seed --porta 5080", "--outro");
    fs::write(project.parent().unwrap().join("Properties/launchSettings.json"), &changed).unwrap();
    ui.click("Abrir launchSettings.json");
    ui.settle();
    ui.press("ctrl-home");
    ui.type_text(" ");
    ui.press("ctrl-s");
    ui.wait_until("a tela mostrar o JSON", |ui| {
        ui.screen(|screen| {
            screen
                .profiles()
                .iter()
                .any(|it| it.name == "http" && it.command_line_args == "--outro")
        })
    });

    ui.click("Perfis de Loja.Api");
    ui.click("http");
    ui.click("Excluir perfil");
    ui.wait_until("o perfil sair do arquivo", |ui| !ui.settings(&project).contains("\"http\""));
}

#[test]
fn user_secrets_open_in_the_editor() {
    let mut ui = Ui::new();
    let project = ui.web_project();
    ui.right_click("Loja.Api");
    ui.shot("622-menu-segredos");
    ui.click("Gerenciar Segredos do Usuário");
    ui.wait_until("o secrets.json abrir", |ui| ui.shows("secrets.json"));
    let csproj = fs::read_to_string(&project).unwrap();
    let id = csproj.split("<UserSecretsId>").nth(1).unwrap().split('<').next().unwrap();
    let file = ui.home.join(format!(".microsoft/usersecrets/{id}/secrets.json"));
    assert_eq!(fs::read_to_string(file).unwrap(), "{\n}\n");
    ui.shot("623-segredos-do-usuario");
}

#[test]
fn project_properties_open_the_screen() {
    let mut ui = Ui::new();
    ui.web_project();
    ui.act(ShowLaunchProfiles);
    ui.wait_until("os perfis aparecerem", |ui| ui.screen(|screen| screen.profiles().len()) == 1);
    assert!(ui.shows("Perfis de Loja.Api"));
}
