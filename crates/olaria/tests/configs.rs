//! Configurations, platforms, SDK and solution filters (OLARIA-028).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

mod common;

use std::{fs, path::PathBuf};

use common::Ui;

const FIXTURE: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../olaria-core/tests/fixtures/configs/dotnet-new.sln");

const PROJECT: &str = "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup>\
                       <OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework>\
                       </PropertyGroup></Project>";

/// The solution `dotnet new sln` writes, with project `L`. `x64` builds `L` as x64, so the whole
/// solution builds at once.
fn console() -> (Ui, PathBuf) {
    let mut ui = Ui::new();
    let root = ui.home.join("projetos/L");
    fs::create_dir_all(root.join("L")).unwrap();
    fs::write(root.join("L/L.csproj"), PROJECT).unwrap();
    fs::write(root.join("L/Program.cs"), "class P {}\n").unwrap();
    let text = fs::read_to_string(FIXTURE).unwrap();
    let text = text
        .replace("Debug|x64.ActiveCfg = Debug|Any CPU", "Debug|x64.ActiveCfg = Debug|x64")
        .replace("Release|x64.ActiveCfg = Release|Any CPU", "Release|x64.ActiveCfg = Release|x64")
        .replace("Release|x64.Build.0 = Release|Any CPU", "Release|x64.Build.0 = Release|x64");
    fs::write(root.join("L.sln"), text).unwrap();
    ui.open_solution(root.join("L.sln"));
    (ui, root)
}

/// Three projects in a `.slnx` without `<Configurations>`.
fn shop(ui: &mut Ui) -> PathBuf {
    let root = ui.home.join("projetos/Loja");
    for name in ["Loja.Api", "Loja.Dominio", "Loja.Infra"] {
        fs::create_dir_all(root.join(name)).unwrap();
        fs::write(root.join(format!("{name}/{name}.csproj")), PROJECT).unwrap();
    }
    let solution = "<Solution>\n  <Project Path=\"Loja.Api/Loja.Api.csproj\" />\n  \
                    <Project Path=\"Loja.Dominio/Loja.Dominio.csproj\" />\n  \
                    <Project Path=\"Loja.Infra/Loja.Infra.csproj\" />\n</Solution>\n";
    fs::write(root.join("Loja.slnx"), solution).unwrap();
    root
}

/// The arguments of the fake `dotnet build` that is running.
fn build_arguments(ui: &mut Ui) -> Vec<String> {
    ui.act(olaria::actions::Build);
    ui.wait_until("a compilação começar", |ui| ui.build_process().is_some());
    let process = ui.build_process().unwrap();
    let line = fs::read(process.join("cmdline")).unwrap();
    let arguments = line.split(|byte| *byte == 0).map(|arg| String::from_utf8_lossy(arg).into());
    let arguments = arguments.collect();
    ui.press("shift-f5");
    ui.wait_until("a compilação parar", |ui| ui.build_process().is_none());
    arguments
}

fn labels(ui: &mut Ui) -> Vec<String> {
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.explorer().read(cx).visible_labels(cx)
    })
}

#[test]
fn release_x64_builds_the_solution_with_that_platform() {
    let (mut ui, root) = console();
    assert!(ui.shows("Configurações da solução"));
    let arguments = build_arguments(&mut ui);
    assert!(arguments.windows(2).any(|pair| pair == ["-c", "Debug"]), "{arguments:?}");
    assert!(!arguments.iter().any(|arg| arg.starts_with("-p:Platform")), "{arguments:?}");

    ui.click("Configurações da solução");
    ui.click("Release");
    ui.click("Plataformas da solução");
    ui.click("x64");
    ui.park_pointer();
    ui.shot("170-configuracao-na-barra");
    let arguments = build_arguments(&mut ui);
    assert!(arguments.iter().any(|arg| arg.ends_with("L.sln")), "{arguments:?}");
    assert!(arguments.windows(2).any(|pair| pair == ["-c", "Release"]), "{arguments:?}");
    assert!(arguments.iter().any(|arg| arg == "-p:Platform=x64"), "{arguments:?}");

    // Release|x86 builds L as Any CPU: each project on its own, with what the solution maps.
    ui.click("Plataformas da solução");
    ui.click("x86");
    let arguments = build_arguments(&mut ui);
    assert!(arguments.iter().any(|arg| arg.ends_with("L.csproj")), "{arguments:?}");
    assert!(!arguments.iter().any(|arg| arg.starts_with("-p:Platform")), "{arguments:?}");
    drop(root);
}

#[test]
fn a_new_configuration_is_written_to_the_solution() {
    let mut ui = Ui::new();
    let root = shop(&mut ui);
    ui.open_solution(root.join("Loja.slnx"));
    ui.act(olaria::actions::ConfigurationManager);
    assert!(ui.shows("Configuração da solução ativa"));
    ui.click("Configuração da solução ativa");
    ui.click("<Novo...>");
    ui.fill("config-name", "Staging");
    ui.click("Criar");
    ui.wait_until("a solução ser gravada", |_| {
        fs::read_to_string(root.join("Loja.slnx")).unwrap().contains("Staging")
    });
    let text = fs::read_to_string(root.join("Loja.slnx")).unwrap();
    assert!(text.contains("<BuildType Name=\"Debug\" />"), "{text}");
    assert!(text.contains("<BuildType Name=\"Staging\" />"), "{text}");

    // Infra is not built in Staging.
    ui.click("Compilar Loja.Infra");
    ui.wait_until("a regra do projeto ser gravada", |_| {
        fs::read_to_string(root.join("Loja.slnx")).unwrap().contains("Build Solution=\"Staging")
    });
    ui.park_pointer();
    ui.shot("171-gerenciador-de-configuracoes");
    ui.click("Fechar");
    assert!(ui.shows("Configurações da solução"));
    let workspace = ui.workspace.clone();
    let active = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.run_choice().build_config()
    });
    assert_eq!(active.configuration, "Staging");
}

#[test]
fn the_sdk_is_pinned_in_global_json() {
    let mut ui = Ui::new();
    let root = shop(&mut ui);
    let tools = "{\n  \"msbuild-sdks\": { \"Meu.Sdk\": \"1.0.0\" }\n}\n";
    fs::write(root.join("global.json"), tools).unwrap();
    ui.open_solution(root.join("Loja.slnx"));
    ui.wait_until("o SDK aparecer", |ui| ui.shows("Escolher o SDK do .NET, em .NET 10.0.116"));
    ui.click("Escolher o SDK do .NET, em .NET 10.0.116");
    ui.shot("172-seletor-de-sdk");
    ui.click(".NET 8.0.404");
    ui.wait_until("o SDK mudar", |ui| ui.shows("Escolher o SDK do .NET, em .NET 8.0.404"));
    let text = fs::read_to_string(root.join("global.json")).unwrap();
    assert!(text.contains("\"version\": \"8.0.404\""), "{text}");
    assert!(text.contains("\"rollForward\": \"latestFeature\""), "{text}");
    assert!(text.contains("Meu.Sdk"), "{text}");

    ui.click("Escolher o SDK do .NET, em .NET 8.0.404");
    ui.click("Usar o mais novo instalado");
    ui.wait_until("o pino sair", |ui| ui.shows("Escolher o SDK do .NET, em .NET 10.0.116"));
    let text = fs::read_to_string(root.join("global.json")).unwrap();
    assert!(!text.contains("version"), "{text}");
    assert!(text.contains("Meu.Sdk"), "{text}");

    // An SDK that is not installed: the bar says so.
    fs::write(root.join("global.json"), "{ \"sdk\": { \"version\": \"9.0.100\" } }").unwrap();
    ui.act(olaria::actions::CloseSolution);
    ui.open_solution(root.join("Loja.slnx"));
    let warning = "O global.json pede o SDK 9.0.100, que não está instalado";
    ui.wait_until("o aviso aparecer", |ui| ui.shows(warning));
}

#[test]
fn a_solution_filter_opens_with_the_other_projects_unloaded() {
    let mut ui = Ui::new();
    let root = shop(&mut ui);
    let filter = r#"{
  "solution": {
    "path": "Loja.slnx",
    "projects": [
      "Loja.Api\\Loja.Api.csproj",
      "Loja.Dominio\\Loja.Dominio.csproj"
    ]
  }
}"#;
    fs::write(root.join("Loja.Web.slnf"), filter).unwrap();
    ui.open_solution(root.join("Loja.Web.slnf"));
    let shown = labels(&mut ui);
    assert!(shown.iter().any(|label| label == "Loja.Api"), "{shown:?}");
    assert!(!shown.iter().any(|label| label.starts_with("Loja.Infra")), "{shown:?}");

    ui.right_click(&shown[0].clone());
    ui.click("Mostrar projetos descarregados");
    let shown = labels(&mut ui);
    assert!(shown.iter().any(|label| label == "Loja.Infra (descarregado)"), "{shown:?}");
    ui.click("Loja.Infra (descarregado)");
    ui.park_pointer();
    ui.shot("173-filtro-de-solucao");
}

#[test]
fn a_project_is_unloaded_and_reloaded() {
    let mut ui = Ui::new();
    let root = shop(&mut ui);
    ui.open_solution(root.join("Loja.slnx"));
    ui.right_click("Loja.Infra");
    ui.click("Descarregar projeto");
    ui.wait_until("o projeto descarregar", |ui| {
        labels(ui).iter().any(|label| label == "Loja.Infra (descarregado)")
    });
    ui.right_click("Loja.Infra (descarregado)");
    ui.click("Recarregar projeto");
    ui.wait_until("o projeto voltar", |ui| labels(ui).iter().any(|label| label == "Loja.Infra"));
}
