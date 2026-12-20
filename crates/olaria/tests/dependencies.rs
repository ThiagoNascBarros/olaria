//! The "Dependências" node of each project and the Reference Manager (OLARIA-026).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

mod common;

use std::{fs, path::PathBuf};

use common::Ui;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};

const FIXTURES: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../olaria-core/tests/fixtures/dependencies");

const SOLUTION: &str = "<Solution>\n  <Project Path=\"Loja.Api/Loja.Api.csproj\" />\n  \
                        <Project Path=\"Loja.Dominio/Loja.Dominio.csproj\" />\n  \
                        <Project Path=\"Loja.Infra/Loja.Infra.csproj\" />\n  \
                        <Project Path=\"Loja.Testes/Loja.Testes.csproj\" />\n</Solution>\n";

const API: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
  <ItemGroup>
    <PackageReference Include="Newtonsoft.Json" Version="12.0.1" />
    <PackageReference Include="Serilog.Sinks.Console" Version="5.0.0" />
  </ItemGroup>
  <ItemGroup>
    <ProjectReference Include="..\Loja.Dominio\Loja.Dominio.csproj" />
  </ItemGroup>
</Project>
"#;

const LIBRARY: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
</Project>
"#;

const TESTS: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
  <ItemGroup>
    <ProjectReference Include="..\Loja.Api\Loja.Api.csproj" />
  </ItemGroup>
</Project>
"#;

/// Four projects: Api uses two packages and Dominio, Testes uses Api, Infra is on its own. Api was
/// restored (its `project.assets.json` is a real one).
fn shop() -> (Ui, PathBuf) {
    shop_with(|_| {})
}

/// Like [`shop`], with `prepare` run on the folder of the fake `dotnet` before the solution opens.
fn shop_with(prepare: impl FnOnce(&std::path::Path)) -> (Ui, PathBuf) {
    let mut ui = Ui::new();
    prepare(ui.home.parent().unwrap());
    let root = ui.home.join("projetos/Loja");
    for (name, text) in [
        ("Loja.Api", API),
        ("Loja.Dominio", LIBRARY),
        ("Loja.Infra", LIBRARY),
        ("Loja.Testes", TESTS),
    ] {
        fs::create_dir_all(root.join(name)).unwrap();
        fs::write(root.join(format!("{name}/{name}.csproj")), text).unwrap();
        fs::write(root.join(format!("{name}/Program.cs")), "class P {}\n").unwrap();
    }
    fs::create_dir_all(root.join("Loja.Api/obj")).unwrap();
    fs::copy(
        format!("{FIXTURES}/project.assets.json"),
        root.join("Loja.Api/obj/project.assets.json"),
    )
    .unwrap();
    fs::write(root.join("Loja.slnx"), SOLUTION).unwrap();
    ui.open_solution(root.join("Loja.slnx"));
    (ui, root)
}

/// Opens a node of the tree, as the right arrow does.
fn expand(ui: &mut Ui, label: &str) {
    ui.click(label);
    ui.press("right");
}

fn api(root: &std::path::Path) -> String {
    fs::read_to_string(root.join("Loja.Api/Loja.Api.csproj")).unwrap()
}

fn count(ui: &mut Ui, label: &str) -> usize {
    ui.with(|window, _| window.find_all_by_label(label).len())
}

fn labels(ui: &mut Ui) -> Vec<String> {
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.explorer().read(cx).visible_labels(cx)
    })
}

#[test]
fn dependencies_come_first_with_packages_projects_and_frameworks() {
    let (mut ui, _root) = shop();
    expand(&mut ui, "Loja.Api");
    ui.wait_until("o nó Dependências aparecer", |ui| ui.shows("Dependências"));
    let shown = labels(&mut ui);
    let api = shown.iter().position(|label| label == "Loja.Api").unwrap();
    assert_eq!(shown[api + 1], "Dependências", "{shown:?}");

    expand(&mut ui, "Dependências");
    let shown = labels(&mut ui);
    let groups: Vec<&str> = shown
        .iter()
        .map(String::as_str)
        .filter(|label| {
            ["Analisadores", "Estruturas", "Pacotes", "Projetos", "Assemblies"].contains(label)
        })
        .collect();
    // In the Visual Studio order; the empty ones are left out.
    assert_eq!(groups, ["Estruturas", "Pacotes", "Projetos"]);

    expand(&mut ui, "Pacotes");
    expand(&mut ui, "Projetos");
    expand(&mut ui, "Estruturas");
    assert!(ui.shows("Newtonsoft.Json (12.0.1)"));
    assert!(ui.shows("Serilog.Sinks.Console (5.0.0)"));
    // The project and the reference to it.
    assert_eq!(count(&mut ui, "Loja.Dominio"), 2);
    assert!(ui.shows("Microsoft.NETCore.App"));
    ui.park_pointer();
    ui.shot("150-dependencias");

    expand(&mut ui, "Serilog.Sinks.Console (5.0.0)");
    assert!(ui.shows("Serilog (3.1.0)"));
    ui.right_click("Serilog (3.1.0)");
    assert!(ui.shows("Instalar como dependência direta"));
    ui.shot("151-transitivos");
    ui.press("escape");

    // Virtual nodes are not files: nothing to rename, copy or delete.
    ui.right_click("Dependências");
    assert!(ui.shows("Adicionar Referência de Projeto..."));
    assert!(ui.shows("Restaurar pacotes NuGet"));
    assert!(!ui.shows("Renomear"));
    assert!(!ui.shows("Excluir"));
    ui.press("escape");
}

#[test]
fn reference_manager_adds_a_project_and_blocks_a_cycle() {
    let (mut ui, root) = shop();
    expand(&mut ui, "Loja.Api");
    ui.wait_until("o nó Dependências aparecer", |ui| ui.shows("Dependências"));
    ui.right_click("Dependências");
    ui.click("Adicionar Referência de Projeto...");
    ui.wait_until("o Gerenciador de Referências abrir", |ui| ui.shows("Referenciar Loja.Infra"));
    // Testes already uses Api: referencing it back would be a cycle.
    assert!(ui.shows("criaria referência circular"));
    ui.click("Referenciar Loja.Infra");
    ui.shot("152-gerenciador-de-referencias");
    ui.click("OK");
    ui.wait_until("a referência ser gravada", |_| api(&root).contains("Loja.Infra"));
    let text = api(&root);
    assert!(
        text.contains(r#"<ProjectReference Include="..\Loja.Infra\Loja.Infra.csproj" />"#),
        "{text}"
    );
    // The rest of the file is as it was.
    assert!(text.contains(r#"<ProjectReference Include="..\Loja.Dominio\Loja.Dominio.csproj" />"#));
    assert!(text.contains(r#"<PackageReference Include="Newtonsoft.Json" Version="12.0.1" />"#));
    ui.wait_until("o projeto aparecer em Projetos", |ui| {
        expand(ui, "Dependências");
        expand(ui, "Projetos");
        labels(ui).iter().filter(|label| *label == "Loja.Infra").count() == 2
    });
}

#[test]
fn removing_a_package_offers_undo() {
    let (mut ui, root) = shop();
    expand(&mut ui, "Loja.Api");
    ui.wait_until("o nó Dependências aparecer", |ui| ui.shows("Dependências"));
    expand(&mut ui, "Dependências");
    expand(&mut ui, "Pacotes");
    ui.right_click("Newtonsoft.Json (12.0.1)");
    ui.click("Remover");
    ui.wait_until("o pacote sair do projeto", |_| !api(&root).contains("Newtonsoft.Json"));
    ui.wait_until("o Desfazer aparecer", |ui| ui.shows("Desfazer"));
    ui.click("Desfazer");
    ui.wait_until("o pacote voltar", |_| api(&root).contains("Newtonsoft.Json"));
    assert!(api(&root).contains(r#"Include="Newtonsoft.Json" Version="12.0.1""#), "{}", api(&root));

    // `Delete` on a project reference removes it too.
    expand(&mut ui, "Projetos");
    ui.press("down");
    ui.press("delete");
    ui.wait_until("a referência sair", |_| !api(&root).contains("Loja.Dominio"));
}

#[test]
fn a_vulnerable_package_warns_up_to_the_project() {
    // The fake `dotnet list package` answers with the real output of the audit.
    let (mut ui, root) = shop_with(|tools| {
        fs::copy(format!("{FIXTURES}/list-vulnerable.json"), tools.join("audit--vulnerable.json"))
            .unwrap();
        fs::copy(format!("{FIXTURES}/list-outdated.json"), tools.join("audit--outdated.json"))
            .unwrap();
        fs::write(tools.join("audit--deprecated.json"), r#"{"version":1,"projects":[]}"#).unwrap();
    });
    expand(&mut ui, "Loja.Api");
    ui.wait_until("o nó Dependências aparecer", |ui| ui.shows("Dependências"));
    expand(&mut ui, "Dependências");
    expand(&mut ui, "Pacotes");
    let workspace = ui.workspace.clone();
    let hints = move |ui: &mut Ui| {
        ui.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.explorer().read(cx).hints(cx)
        })
    };
    // The newer version only comes from the audit.
    ui.wait_until("a auditoria terminar", |ui| {
        hints(ui).iter().any(|(_, hint)| hint.contains("6.1.2"))
    });
    let hints = hints(&mut ui);
    let newtonsoft = hints.iter().find(|(label, _)| label == "Newtonsoft.Json (12.0.1)").unwrap();
    assert!(newtonsoft.1.contains("severidade alta"), "{hints:?}");
    assert!(newtonsoft.1.contains("GHSA"), "{hints:?}");
    let serilog =
        hints.iter().find(|(label, _)| label.starts_with("Serilog.Sinks.Console")).unwrap();
    assert!(serilog.1.contains("6.1.2"), "{hints:?}");
    // The project, "Dependências", "Pacotes" and the package: four red marks.
    let marks = ui.with(|window, _| window.find_all_by_label("Problema grave").len());
    assert_eq!(marks, 4);
    drop(root);
    // The package's own mark is the last one: its hint is the one in the picture.
    let position = ui.with(|window, _| {
        window.find_all_by_label("Problema grave").last().unwrap().bounds().center()
    });
    ui.with(|window, cx| window.pointer_move(position, None, cx));
    ui.settle();
    ui.shot("153-pacote-vulneravel");
}
