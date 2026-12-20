//! "Propriedades" tab of a project (OLARIA-025).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::Ui;
use gpui_kit::test::TestWindowExt as _;
use olaria_core::dotnet::csproj::{Origin, PropertyState};

const SOLUTION: &str = "<Solution>\n  <Project Path=\"Loja.Api/Loja.Api.csproj\" />\n</Solution>\n";
const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">

  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <!-- a loja roda no .NET 10 -->
    <TargetFramework>net10.0</TargetFramework>
    <ImplicitUsings>enable</ImplicitUsings>
    <Nullable>disable</Nullable>
  </PropertyGroup>

</Project>
"#;

/// A solution with one project and a `Directory.Build.props` that sets the C# version.
fn project() -> (Ui, PathBuf) {
    let mut ui = Ui::new();
    let root = ui.home.join("projetos/Loja");
    fs::create_dir_all(root.join("Loja.Api")).unwrap();
    let csproj = root.join("Loja.Api/Loja.Api.csproj");
    fs::write(&csproj, PROJECT).unwrap();
    fs::write(root.join("Loja.Api/Program.cs"), "class P {}\n").unwrap();
    fs::write(
        root.join("Directory.Build.props"),
        "<Project>\n  <PropertyGroup>\n    <LangVersion>preview</LangVersion>\n  </PropertyGroup>\n</Project>\n",
    )
    .unwrap();
    fs::write(root.join("Loja.slnx"), SOLUTION).unwrap();
    ui.open_solution(root.join("Loja.slnx"));
    (ui, csproj)
}

fn states(ui: &mut Ui, csproj: &Path) -> Option<Vec<PropertyState>> {
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        let panel = editor.properties_of(csproj, cx)?;
        Some(panel.read(cx).states().to_vec())
    })
}

fn value(ui: &mut Ui, csproj: &Path, name: &str) -> Option<String> {
    let states = states(ui, csproj)?;
    states.into_iter().find(|s| s.spec.name == name).map(|s| s.value)
}

/// Opens the tab from the project's menu and waits for the file to be read.
fn open_properties(ui: &mut Ui, csproj: &Path) {
    ui.right_click("Loja.Api");
    ui.click("Propriedades");
    ui.wait_until("as propriedades lidas", |ui| {
        value(ui, csproj, "Nullable").as_deref() == Some("disable")
    });
    ui.park_pointer();
}

/// Finds the property with the search, then picks an option of its list.
fn choose(ui: &mut Ui, property: &str, option: &str) {
    ui.fill("properties-query", property);
    ui.click(property);
    ui.click(option);
    ui.fill("properties-query", "");
}

fn wait_for_file(ui: &mut Ui, csproj: &Path, text: &str) -> String {
    ui.wait_until(text, |_| fs::read_to_string(csproj).unwrap().contains(text));
    fs::read_to_string(csproj).unwrap()
}

#[test]
fn opens_from_the_menu_and_alt_enter_and_writes_only_the_changed_line() {
    let (mut ui, csproj) = project();
    open_properties(&mut ui, &csproj);
    assert!(ui.shows("Tipo de saída"));
    assert!(ui.shows("Estrutura de destino"));
    ui.shot("140-propriedades-aplicacao");

    // Alt+Enter on the same project brings the same tab back.
    ui.click("Loja.Api");
    ui.press("alt-enter");
    let workspace = ui.workspace.clone();
    let tabs = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.properties_of(&csproj, cx).is_some()
    });
    assert!(tabs);

    choose(&mut ui, "Nullable", "Habilitar");
    let after = wait_for_file(&mut ui, &csproj, "<Nullable>enable</Nullable>");
    assert_eq!(
        after,
        PROJECT.replace("<Nullable>disable</Nullable>", "<Nullable>enable</Nullable>")
    );
    ui.wait_until("a tela relida", |ui| {
        value(ui, &csproj, "Nullable").as_deref() == Some("enable")
    });

    // A text field writes on Enter; an invalid value stays on screen and is not written.
    ui.fill("properties-query", "namespace");
    ui.fill("field:RootNamespace:None", "Loja..Api");
    ui.press("enter");
    assert!(!fs::read_to_string(&csproj).unwrap().contains("RootNamespace"));
    ui.fill("field:RootNamespace:None", "Loja.Api");
    ui.press("enter");
    let after = wait_for_file(&mut ui, &csproj, "<RootNamespace>Loja.Api</RootNamespace>");
    assert!(after.contains("    <Nullable>enable</Nullable>\n    <RootNamespace>Loja.Api</RootNamespace>\n  </PropertyGroup>"));
}

#[test]
fn per_configuration_values_and_inherited_ones() {
    let (mut ui, csproj) = project();
    open_properties(&mut ui, &csproj);
    ui.click("Build › Geral");
    ui.click("Especificar Símbolos de compilação condicional por configuração");
    wait_for_file(&mut ui, &csproj, "'$(Configuration)|$(Platform)'=='Release|AnyCPU'");
    ui.wait_until("as linhas por configuração", |ui| {
        let states = states(ui, &csproj).unwrap();
        states.iter().any(|s| s.spec.name == "DefineConstants" && s.per_config.len() == 2)
    });
    ui.fill("field:DefineConstants:Some(0)", "TRACE;LOCAL");
    ui.press("enter");
    let after = wait_for_file(&mut ui, &csproj, "<DefineConstants>TRACE;LOCAL</DefineConstants>");
    assert!(after.contains(
        "<PropertyGroup Condition=\"'$(Configuration)|$(Platform)'=='Debug|AnyCPU'\">\n    <DefineConstants>TRACE;LOCAL</DefineConstants>"
    ));
    ui.park_pointer();
    ui.shot("141-propriedades-por-configuracao");

    // LangVersion comes from Directory.Build.props, by MSBuild.
    ui.wait_until("o valor herdado", |ui| {
        let states = states(ui, &csproj).unwrap();
        states.iter().any(|s| {
            s.spec.name == "LangVersion" && matches!(s.origin, Some(Origin::BuildProps(_)))
        })
    });
    ui.click("Build › Avançado");
    ui.park_pointer();
    ui.shot("143-propriedades-herdada");
}

#[test]
fn search_filters_pages_and_sections() {
    let (mut ui, csproj) = project();
    open_properties(&mut ui, &csproj);
    ui.fill("properties-query", "nullable");
    assert!(ui.shows("Nullable"));
    assert!(!ui.shows("Tipo de saída"));
    assert!(!ui.shows("Build › Geral"));
    assert!(ui.shows("Aplicação › Geral"));
    ui.park_pointer();
    ui.shot("142-propriedades-busca");
}

#[test]
fn the_project_file_tab_reloads_and_unsaved_changes_are_asked_about() {
    let (mut ui, csproj) = project();
    ui.right_click("Loja.Api");
    ui.click("Editar arquivo de projeto");
    open_properties(&mut ui, &csproj);
    choose(&mut ui, "Nullable", "Avisos");
    wait_for_file(&mut ui, &csproj, "<Nullable>warnings</Nullable>");
    let workspace = ui.workspace.clone();
    let tab_text = |ui: &mut Ui| {
        let workspace = workspace.clone();
        let csproj = csproj.clone();
        ui.with(move |_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.find(&csproj, cx).unwrap().read(cx).text(cx).to_string()
        })
    };
    ui.wait_until("a aba XML recarregada", |ui| {
        tab_text(ui).contains("<Nullable>warnings</Nullable>")
    });

    // Typing in the XML tab, then changing a property: asks first.
    let panel = {
        let workspace = workspace.clone();
        let csproj = csproj.clone();
        ui.with(move |_, cx| {
            workspace.read(cx).editor().unwrap().read(cx).find(&csproj, cx).unwrap()
        })
    };
    {
        let (workspace, panel) = (workspace.clone(), panel.clone());
        ui.with(move |window, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor.update(cx, |editor, cx| editor.activate(&panel, window, cx));
        });
    }
    ui.settle();
    ui.press("ctrl-home");
    ui.with(|window, cx| window.input("<!-- nota nova -->\n", cx));
    ui.settle();
    assert!(ui.with(move |_, cx| panel.read(cx).is_dirty()));
    ui.click("Loja.Api");
    ui.press("alt-enter");
    choose(&mut ui, "Nullable", "Habilitar");
    assert!(ui.shows("Salvar"));
    ui.shot("144-csproj-alteracoes-nao-salvas");
    ui.click("Salvar");
    let after = wait_for_file(&mut ui, &csproj, "<Nullable>enable</Nullable>");
    assert!(after.contains("<!-- nota nova -->"));
    ui.wait_until("a aba XML com as duas mudanças", |ui| {
        let text = tab_text(ui);
        text.contains("<Nullable>enable</Nullable>") && text.contains("nota nova")
    });
}
