//! "NuGet - Solução": packages of every project, updates in a batch, consolidation, central
//! management, sources and credentials (OLARIA-029).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::Ui;
use olaria::views::editor::EditorEvent;

fn project(packages: &[(&str, &str)]) -> String {
    let items: String = packages
        .iter()
        .map(|(id, version)| {
            format!("    <PackageReference Include=\"{id}\" Version=\"{version}\" />\n")
        })
        .collect();
    format!(
        "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup>\n    <TargetFramework>net10.0</TargetFramework>\n  </PropertyGroup>\n  <ItemGroup>\n{items}  </ItemGroup>\n</Project>\n"
    )
}

/// One package of a listing: id, version and the latest version.
type Listed<'a> = (&'a str, &'a str, Option<&'a str>);

/// What `dotnet list package --format json` answers for `projects` (file, id, version, latest).
fn listing(projects: &[(&Path, &[Listed])]) -> String {
    let projects: Vec<String> = projects
        .iter()
        .map(|(path, packages)| {
            let packages: Vec<String> = packages
                .iter()
                .map(|(id, version, latest)| {
                    let latest = latest.map(|l| format!(", \"latestVersion\": \"{l}\"")).unwrap_or_default();
                    format!("{{\"id\": \"{id}\", \"requestedVersion\": \"{version}\", \"resolvedVersion\": \"{version}\"{latest}}}")
                })
                .collect();
            format!(
                "{{\"path\": \"{}\", \"frameworks\": [{{\"framework\": \"net10.0\", \"topLevelPackages\": [{}]}}]}}",
                path.display(),
                packages.join(",")
            )
        })
        .collect();
    format!("{{\"version\": 1, \"projects\": [{}]}}", projects.join(","))
}

/// Api uses Serilog 4.0.0, Worker 4.1.0 (the newest) and both use xunit 2.9.2.
fn shop(prepare: impl FnOnce(&Path, &Path)) -> (Ui, PathBuf) {
    let mut ui = Ui::new();
    let root = ui.home.join("projetos/Loja");
    let api = root.join("Loja.Api/Loja.Api.csproj");
    let worker = root.join("Loja.Worker/Loja.Worker.csproj");
    for (file, text) in [
        (&api, project(&[("Serilog", "4.0.0"), ("xunit", "2.9.2")])),
        (&worker, project(&[("Serilog", "4.1.0"), ("xunit", "2.9.2")])),
    ] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    fs::write(
        root.join("Loja.slnx"),
        "<Solution>\n  <Project Path=\"Loja.Api/Loja.Api.csproj\" />\n  <Project Path=\"Loja.Worker/Loja.Worker.csproj\" />\n</Solution>\n",
    )
    .unwrap();
    let fake = ui.home.parent().unwrap().to_path_buf();
    let installed: [(&Path, &[Listed]); 2] = [
        (&api, &[("Serilog", "4.0.0", None), ("xunit", "2.9.2", None)]),
        (&worker, &[("Serilog", "4.1.0", None), ("xunit", "2.9.2", None)]),
    ];
    fs::write(fake.join("audit--format.json"), listing(&installed)).unwrap();
    let outdated: [(&Path, &[Listed]); 1] = [(&api, &[("Serilog", "4.0.0", Some("4.1.0"))])];
    fs::write(fake.join("audit--outdated.json"), listing(&outdated)).unwrap();
    prepare(&fake, &root);
    ui.open_solution(root.join("Loja.slnx"));
    (ui, root)
}

fn open_panel(ui: &mut Ui) {
    ui.act(olaria::actions::ManageSolutionPackages);
    ui.wait_until("os pacotes da solução", |ui| ui.shows("Atualizações (1)"));
    ui.park_pointer();
}

fn is_busy(ui: &mut Ui) -> bool {
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.solution_packages().unwrap().read(cx).is_busy()
    })
}

fn api(root: &Path) -> String {
    fs::read_to_string(root.join("Loja.Api/Loja.Api.csproj")).unwrap()
}

fn open_file(ui: &mut Ui, path: PathBuf) {
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |_, cx| cx.emit(EditorEvent::OpenFile(path)));
    });
    ui.settle();
}

#[test]
fn updates_go_in_one_batch_after_a_preview() {
    let (mut ui, root) = shop(|_, _| {});
    open_panel(&mut ui);
    assert!(ui.shows("Consolidar (1)"));
    ui.click("Atualizações (1)");
    ui.click("Selecionar todos os pacotes");
    ui.click("Serilog");
    ui.park_pointer();
    ui.shot("180-nuget-solucao-atualizacoes");
    ui.click("Atualizar os pacotes marcados");
    assert!(ui.shows("Aplicar"));
    ui.shot("181-nuget-previa");
    ui.click("Aplicar");
    ui.wait_until("o Api atualizado", |_| {
        api(&root).contains("Include=\"Serilog\" Version=\"4.1.0\"")
    });
    // Only the project behind changes.
    let worker = fs::read_to_string(root.join("Loja.Worker/Loja.Worker.csproj")).unwrap();
    assert_eq!(worker, project(&[("Serilog", "4.1.0"), ("xunit", "2.9.2")]));
    ui.wait_until("a instalação terminar", |ui| !is_busy(ui));
    let title = "NuGet - Solução: Loja";
    assert!(ui.shows(title));
    ui.click(&format!("Fechar {title}"));
    assert!(!ui.shows(title));
}

#[test]
fn consolidating_evens_out_the_versions_and_a_failed_restore_changes_nothing() {
    let (mut ui, root) = shop(|fake, _| fs::write(fake.join("restore-falha"), "").unwrap());
    open_panel(&mut ui);
    ui.click("Consolidar (1)");
    ui.click("Serilog");
    ui.park_pointer();
    ui.shot("182-nuget-consolidar");
    ui.click("Consolidar");
    ui.click("Aplicar");
    let failed = ui.home.parent().unwrap().join("restore.falhou");
    ui.wait_until("a restauração falhar", |_| failed.is_file());
    ui.wait_until("o painel livre", |ui| ui.shows("Consolidar") && !is_busy(ui));
    assert_eq!(api(&root), project(&[("Serilog", "4.0.0"), ("xunit", "2.9.2")]));

    fs::remove_file(ui.home.parent().unwrap().join("restore-falha")).unwrap();
    ui.click("Consolidar");
    ui.click("Aplicar");
    ui.wait_until("o Api consolidado", |_| api(&root).contains("Version=\"4.1.0\""));
}

#[test]
fn converting_to_central_management_writes_the_props() {
    let (mut ui, root) = shop(|_, _| {});
    ui.right_click("Solução Loja");
    ui.click("Converter para gerenciamento central de pacotes...");
    ui.click("Converter");
    let props = root.join("Directory.Packages.props");
    ui.wait_until("o Directory.Packages.props", |_| props.is_file());
    let text = fs::read_to_string(&props).unwrap();
    assert!(text.contains("<PackageVersion Include=\"Serilog\" Version=\"4.1.0\" />"), "{text}");
    assert!(text.contains("<PackageVersion Include=\"xunit\" Version=\"2.9.2\" />"), "{text}");
    assert!(api(&root).contains("<PackageReference Include=\"Serilog\" />"));
    open_panel(&mut ui);
    assert!(!ui.shows("Consolidar (1)"));
    open_file(&mut ui, props);
    ui.park_pointer();
    ui.shot("184-nuget-cpm");
}

#[test]
fn sources_show_where_they_come_from() {
    let (mut ui, root) = shop(|_, root| {
        fs::write(
            root.join("NuGet.config"),
            "<configuration>\n  <packageSources>\n    <add key=\"Empresa\" value=\"https://pacotes.empresa/v3/index.json\" />\n  </packageSources>\n</configuration>\n",
        )
        .unwrap();
    });
    open_panel(&mut ui);
    ui.click("Fontes de pacotes");
    ui.wait_until("a lista de fontes", |ui| ui.shows("Habilitar Empresa"));
    ui.park_pointer();
    ui.shot("183-nuget-fontes");
    ui.click("Habilitar Empresa");
    let log = ui.home.parent().unwrap().join("nuget.log");
    ui.wait_until("o dotnet nuget", |_| log.is_file());
    let text = fs::read_to_string(log).unwrap();
    let config = root.join("NuGet.config");
    assert_eq!(
        text.trim(),
        format!("nuget disable source Empresa --configfile {}", config.display())
    );
}

#[test]
fn a_private_source_asks_for_the_login_once() {
    let (mut ui, root) = shop(|fake, root| {
        fs::write(fake.join("restore-401"), "").unwrap();
        fs::write(
            root.join("NuGet.config"),
            "<configuration><packageSources><add key=\"Empresa\" value=\"https://pacotes.empresa/v3/index.json\" /></packageSources></configuration>",
        )
        .unwrap();
    });
    open_panel(&mut ui);
    ui.click("Atualizações (1)");
    ui.click("Selecionar todos os pacotes");
    ui.click("Atualizar os pacotes marcados");
    ui.click("Aplicar");
    ui.wait_until("o pedido de login", |ui| ui.shows("Usuário"));
    ui.fill("credential-user", "ana");
    ui.fill("credential-password", "s3gredo");
    ui.click("Entrar");
    ui.wait_until("o Api atualizado", |_| api(&root).contains("Version=\"4.1.0\""));
    // The password is in no file of the solution.
    let config = fs::read_to_string(root.join("NuGet.config")).unwrap();
    assert!(!config.contains("s3gredo"));
}
