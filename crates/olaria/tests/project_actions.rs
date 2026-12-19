//! Commands of the solution and project nodes in the tree (OLARIA-018 to OLARIA-020).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

mod common;

use std::{fs, path::PathBuf};

use common::Ui;

const SOLUTION: &str = "<Solution>\n  <Project Path=\"Loja.Api/Loja.Api.csproj\" />\n  \
                        <Project Path=\"Loja.Dominio/Loja.Dominio.csproj\" />\n</Solution>\n";
const PROJECT: &str = "<Project Sdk=\"Microsoft.NET.Sdk\">\n</Project>\n";

/// A solution with two projects, written by hand and opened.
fn two_projects() -> (Ui, PathBuf) {
    let mut ui = Ui::new();
    let root = ui.home.join("projetos/Loja");
    for name in ["Loja.Api", "Loja.Dominio"] {
        fs::create_dir_all(root.join(name)).unwrap();
        fs::write(root.join(format!("{name}/{name}.csproj")), PROJECT).unwrap();
        fs::write(root.join(format!("{name}/Program.cs")), "class P {}\n").unwrap();
    }
    fs::write(root.join("Loja.slnx"), SOLUTION).unwrap();
    ui.open_solution(root.join("Loja.slnx"));
    (ui, root)
}

fn clipboard(ui: &mut Ui) -> Option<String> {
    ui.with(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

#[test]
fn copy_full_path_and_edit_project_file() {
    let (mut ui, root) = two_projects();
    ui.right_click("Loja.Api");
    ui.shot("107-menu-do-projeto");
    ui.click("Copiar caminho completo");
    let csproj = root.join("Loja.Api/Loja.Api.csproj");
    assert_eq!(clipboard(&mut ui), Some(csproj.to_string_lossy().into_owned()));

    ui.right_click("Loja.Dominio");
    ui.click("Editar arquivo de projeto");
    let workspace = ui.workspace.clone();
    let open = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        let active = editor.active().unwrap().read(cx);
        active.document().path().to_path_buf()
    });
    assert_eq!(open, root.join("Loja.Dominio/Loja.Dominio.csproj"));
    ui.shot("108-editar-arquivo-de-projeto");
}

#[test]
fn manage_packages_opens_on_the_project_clicked() {
    let (mut ui, root) = two_projects();
    ui.right_click("Loja.Dominio");
    ui.click("Gerenciar pacotes NuGet...");
    let workspace = ui.workspace.clone();
    let chosen = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.packages().unwrap().read(cx).project().map(PathBuf::from)
    });
    assert_eq!(chosen, Some(root.join("Loja.Dominio/Loja.Dominio.csproj")));
    ui.shot("109-pacotes-do-projeto");
}

#[test]
fn renaming_the_solution_keeps_tabs_and_recents() {
    let (mut ui, root) = two_projects();
    ui.click("Loja.Api");
    ui.press("right");
    ui.double_click("Program.cs");
    ui.right_click("Solução Loja");
    ui.click("Renomear");
    assert!(ui.shows("Nome"));
    ui.type_text("Mercado");
    ui.shot("110-renomear-solucao");
    ui.press("enter");

    assert!(root.join("Mercado.slnx").is_file());
    assert!(!root.join("Loja.slnx").exists());
    assert!(ui.shows("Solução Mercado"));
    let workspace = ui.workspace.clone();
    let tabs = ui.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).documents().count());
    assert_eq!(tabs, 1);
    let renamed = root.join("Mercado.slnx");
    ui.wait_until("o recente mudar", |ui| {
        let workspace = ui.workspace.clone();
        ui.with(|_, cx| workspace.read(cx).recent_paths()).contains(&renamed)
    });
    let recents = ui.with(|_, cx| workspace.read(cx).recent_paths());
    assert!(!recents.contains(&root.join("Loja.slnx")), "{recents:?}");
    ui.shot("111-solucao-renomeada");
}

#[test]
#[ignore = "usa o SDK do .NET"]
fn building_a_project_builds_only_that_project() {
    let mut ui =
        Ui::with_dotnet(|_| olaria_core::dotnet::Dotnet::locate(&std::env::home_dir().unwrap()));
    let root = ui.home.join("Loja");
    let dotnet = |arguments: &[&str]| {
        let mut command = std::process::Command::new("dotnet");
        let output = command.args(arguments).current_dir(&root).output().unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    fs::create_dir_all(&root).unwrap();
    dotnet(&["new", "sln", "--format", "slnx", "-n", "Loja"]);
    dotnet(&["new", "classlib", "-n", "Loja.Api", "-o", "Loja.Api"]);
    dotnet(&["new", "classlib", "-n", "Loja.Dominio", "-o", "Loja.Dominio"]);
    dotnet(&["sln", "Loja.slnx", "add", "Loja.Api", "Loja.Dominio"]);
    ui.open_solution(root.join("Loja.slnx"));

    ui.right_click("Loja.Dominio");
    ui.shot("112-compilar-so-o-projeto");
    // "Compilar" is also in the menu bar; "Recompilar" is only here, and builds the same way.
    ui.click("Recompilar");
    assert!(ui.is_building(), "a compilação não começou");
    ui.wait_seconds(300, "a compilação terminar", |ui| !ui.is_building());
    // Under `bin/Debug/<framework>/`, whichever framework the installed SDK targets.
    let built = |name: &str| {
        let frameworks = fs::read_dir(root.join(format!("{name}/bin/Debug"))).into_iter().flatten();
        frameworks.flatten().any(|framework| framework.path().join(format!("{name}.dll")).exists())
    };
    assert!(built("Loja.Dominio"), "saída:\n{}", ui.output());
    assert!(!built("Loja.Api"));
}

fn projects_in(solution: &std::path::Path) -> Vec<String> {
    let solution = olaria_core::dotnet::solution::Solution::open(solution).unwrap();
    solution.projects().iter().map(|project| project.name.clone()).collect()
}

#[test]
fn adds_a_new_project_to_the_open_solution() {
    let (mut ui, root) = two_projects();
    ui.right_click("Solução Loja");
    ui.click("Adicionar");
    ui.click("Novo projeto...");
    assert!(ui.shows("Adicionar projeto"));
    ui.fill("name", "Loja.Testes");
    ui.shot("113-adicionar-projeto");
    ui.click("Adicionar projeto");
    ui.wait_until("o projeto entrar na solução", |ui| ui.shows("Loja.Testes"));

    let csproj = root.join("Loja.Testes/Loja.Testes.csproj");
    assert!(csproj.is_file());
    assert_eq!(projects_in(&root.join("Loja.slnx")), ["Loja.Api", "Loja.Dominio", "Loja.Testes"]);
    let hidden = fs::read_dir(&root).unwrap().flatten();
    assert!(hidden.into_iter().all(|e| !e.file_name().to_string_lossy().starts_with('.')));
    ui.shot("114-projeto-adicionado");
}

#[test]
fn removing_a_project_asks_before_losing_unsaved_tabs() {
    let (mut ui, root) = two_projects();
    let program = root.join("Loja.Dominio/Program.cs");
    ui.click("Loja.Dominio");
    ui.press("right");
    ui.double_click("Program.cs");
    ui.type_text("// alteração");
    ui.right_click("Loja.Dominio");
    ui.click("Remover da solução");
    ui.click("Remover");
    ui.wait_until("perguntar sobre as alterações", |ui| ui.shows("Salvar as alterações?"));
    ui.shot("116-remover-com-alteracoes");

    ui.click("Cancelar");
    ui.wait_until("manter o projeto", |ui| !ui.shows("Salvar as alterações?"));
    assert!(ui.shows("Loja.Dominio"));
    let workspace = ui.workspace.clone();
    let tabs = ui.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).documents().count());
    assert_eq!(tabs, 1);

    ui.right_click("Loja.Dominio");
    ui.click("Remover da solução");
    ui.click("Remover");
    ui.wait_until("perguntar sobre as alterações", |ui| ui.shows("Salvar as alterações?"));
    ui.click("Não salvar");
    ui.wait_until("o projeto sair da árvore", |ui| !ui.shows("Loja.Dominio"));

    assert_eq!(projects_in(&root.join("Loja.slnx")), ["Loja.Api"]);
    assert_eq!(fs::read_to_string(&program).unwrap(), "class P {}\n");
    let tabs = ui.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).documents().count());
    assert_eq!(tabs, 0);
}

#[test]
fn removing_a_project_keeps_its_files_and_closes_its_tabs() {
    let (mut ui, root) = two_projects();
    ui.click("Loja.Dominio");
    ui.press("right");
    ui.double_click("Program.cs");
    ui.right_click("Loja.Dominio");
    ui.click("Remover da solução");
    assert!(ui.shows("Remover Loja.Dominio"));
    ui.shot("115-remover-projeto");
    ui.click("Remover");
    ui.wait_until("o projeto sair da árvore", |ui| !ui.shows("Loja.Dominio"));

    assert_eq!(projects_in(&root.join("Loja.slnx")), ["Loja.Api"]);
    assert!(root.join("Loja.Dominio/Loja.Dominio.csproj").is_file());
    let workspace = ui.workspace.clone();
    let tabs = ui.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).documents().count());
    assert_eq!(tabs, 0);
}

const CONSOLE: &str = "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup>\n    \
                       <OutputType>Exe</OutputType>\n  </PropertyGroup>\n</Project>\n";

fn startup_of(ui: &mut Ui) -> (Option<PathBuf>, Option<PathBuf>) {
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        let bold = editor.explorer().read(cx).startup().map(PathBuf::from);
        (editor.run_choice().project.clone(), bold)
    })
}

#[test]
fn the_startup_project_is_chosen_in_the_tree_and_survives_reopening() {
    let mut ui = Ui::new();
    let root = ui.home.join("projetos/Loja");
    for name in ["Loja.Api", "Loja.Dominio"] {
        fs::create_dir_all(root.join(name)).unwrap();
        fs::write(root.join(format!("{name}/{name}.csproj")), CONSOLE).unwrap();
    }
    fs::write(root.join("Loja.slnx"), SOLUTION).unwrap();
    ui.open_solution(root.join("Loja.slnx"));
    let (api, dominio) =
        (root.join("Loja.Api/Loja.Api.csproj"), root.join("Loja.Dominio/Loja.Dominio.csproj"));
    ui.wait_until("os projetos executáveis", |ui| startup_of(ui).0.is_some());
    assert_eq!(startup_of(&mut ui), (Some(api.clone()), Some(api.clone())));

    ui.right_click("Loja.Dominio");
    ui.shot("117-definir-inicializacao");
    ui.click("Definir como projeto de inicialização");
    assert_eq!(startup_of(&mut ui), (Some(dominio.clone()), Some(dominio.clone())));
    ui.shot("118-inicializacao-em-negrito");

    ui.open_solution(root.join("Loja.slnx"));
    ui.wait_until("os projetos executáveis", |ui| startup_of(ui).0.is_some());
    assert_eq!(startup_of(&mut ui), (Some(dominio.clone()), Some(dominio)));
}

#[test]
fn the_current_selection_follows_the_active_file() {
    let mut ui = Ui::new();
    let root = ui.home.join("projetos/Loja");
    for name in ["Loja.Api", "Loja.Dominio"] {
        fs::create_dir_all(root.join(name)).unwrap();
        fs::write(root.join(format!("{name}/{name}.csproj")), CONSOLE).unwrap();
        fs::write(root.join(format!("{name}/{name}.cs")), "class A {}\n").unwrap();
    }
    fs::write(root.join("Loja.slnx"), SOLUTION).unwrap();
    ui.open_solution(root.join("Loja.slnx"));
    ui.wait_until("os projetos executáveis", |ui| startup_of(ui).0.is_some());

    ui.right_click("Solução Loja");
    ui.click("Configurar projetos de inicialização...");
    ui.click("Seleção atual");
    ui.click("Aplicar");
    ui.click("Loja.Dominio");
    ui.press("right");
    ui.double_click("Loja.Dominio.cs");
    let dominio = root.join("Loja.Dominio/Loja.Dominio.csproj");
    assert_eq!(startup_of(&mut ui).0, Some(dominio));
}
