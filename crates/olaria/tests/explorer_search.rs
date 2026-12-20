//! Search, filters, "Mostrar todos os arquivos", sync and scope of the "Soluções" tree
//! (OLARIA-027).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

mod common;

use std::{fs, path::Path, process::Command};

use common::Ui;
use olaria::actions::{
    CloseDocument, ExplorerFilterOpen, ExplorerSearch, ExplorerSyncActive, ToggleTrackActive,
};

const SOLUTION: &str = r#"<Solution>
  <Project Path="Loja.Api/Loja.Api.csproj" />
  <Project Path="Loja.Dominio/Loja.Dominio.csproj" />
</Solution>
"#;
const PROJECT: &str = "<Project Sdk=\"Microsoft.NET.Sdk\" />\n";

/// The files of the solution, before opening it.
fn files() -> Ui {
    let ui = Ui::new();
    let root = ui.home.join("projetos/Loja");
    let files = [
        ("Loja.Api/Loja.Api.csproj", PROJECT),
        ("Loja.Api/Program.cs", "class Program {}\n"),
        ("Loja.Api/Controllers/PedidosController.cs", "class PedidosController {}\n"),
        ("Loja.Api/Servicos/PedidoServico.cs", "class PedidoServico {}\n"),
        ("Loja.Api/Servicos/Frete.cs", "class Frete {}\n"),
        ("Loja.Api/bin/Debug/Loja.Api.dll", ""),
        ("Loja.Api/obj/project.assets.json", "{}"),
        ("Loja.Dominio/Loja.Dominio.csproj", PROJECT),
        ("Loja.Dominio/Pedido.cs", "class Pedido { decimal CalcularFrete() => 0; }\n"),
        ("Loja.Dominio/Cliente.cs", "class Cliente {}\n"),
    ];
    for (file, text) in files {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::write(root.join("Loja.slnx"), SOLUTION).unwrap();
    ui
}

/// A solution with two projects, a few folders and build output, open.
fn solution() -> Ui {
    let mut ui = files();
    let root = ui.home.join("projetos/Loja");
    ui.open_solution(root.join("Loja.slnx"));
    ui
}

fn git(folder: &Path, arguments: &[&str]) {
    let output = Command::new("git").current_dir(folder).args(arguments).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

impl Ui {
    fn tree(&mut self) -> Vec<String> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.explorer().read(cx).visible_labels(cx)
        })
    }

    fn selected_in_tree(&mut self) -> Option<String> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor()?.read(cx);
            editor.explorer().read(cx).selected_label(cx)
        })
    }

    fn wait_tree(&mut self, what: &str, expected: &[&str]) {
        self.wait_until(what, |ui| ui.tree() == expected);
    }

    fn clear_search(&mut self) {
        self.with(|window, cx| {
            use gpui_kit::test::TestWindowExt as _;
            window.click("explorer-search", cx);
            window.press("ctrl-a", cx);
            window.press("backspace", cx);
        });
        self.settle();
    }

    fn open_tabs(&mut self) -> usize {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).documents().count())
    }
}

#[test]
fn search_shows_matches_with_their_folders_and_restores_the_tree() {
    let mut ui = solution();
    ui.wait_until("a solução aberta", |ui| ui.tree().len() > 1);
    let before = ui.tree();

    // Ctrl+; from anywhere puts the cursor in the box.
    ui.act(ExplorerSearch);
    ui.type_text("pedido");
    ui.wait_tree(
        "os resultados da busca",
        &[
            "Solução Loja",
            "Loja.Api",
            "Controllers",
            "PedidosController.cs",
            "Servicos",
            "PedidoServico.cs",
            "Loja.Dominio",
            "Pedido.cs",
        ],
    );
    ui.park_pointer();
    ui.shot("160-busca-na-arvore");

    // The filtered tree keeps the menu and its commands.
    ui.right_click("PedidoServico.cs");
    assert_eq!(ui.selected_in_tree().as_deref(), Some("PedidoServico.cs"));
    assert!(ui.shows("Renomear"));
    ui.press("escape");

    // Every word must match.
    ui.fill("explorer-search", "servico pedido");
    ui.wait_tree(
        "a busca com duas palavras",
        &["Solução Loja", "Loja.Api", "Servicos", "PedidoServico.cs"],
    );

    // Clearing the box brings the tree back as it was, with the selected file still in view.
    ui.clear_search();
    ui.wait_until("a árvore de antes", |ui| {
        let after = ui.tree();
        let mut rest = after.iter();
        before.iter().all(|label| rest.any(|shown| shown == label))
            && after.contains(&"PedidoServico.cs".to_string())
    });
    assert_eq!(ui.selected_in_tree().as_deref(), Some("PedidoServico.cs"));
}

#[test]
fn search_inside_files_marks_what_it_found_by_contents() {
    let mut ui = solution();
    ui.click("Opções de pesquisa");
    ui.click("Pesquisar dentro do conteúdo dos arquivos");
    ui.fill("explorer-search", "CalcularFrete");
    ui.wait_tree("o arquivo achado pelo conteúdo", &["Solução Loja", "Loja.Dominio", "Pedido.cs"]);
    let workspace = ui.workspace.clone();
    let found = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.explorer().read(cx).found_by_contents()
    });
    assert_eq!(found.len(), 1);
    assert!(found[0].ends_with("Loja.Dominio/Pedido.cs"));

    // Nothing found says so.
    ui.fill("explorer-search", "nada-com-esse-nome");
    ui.wait_until("o aviso de nenhum resultado", |ui| ui.shows("Nenhum resultado."));
}

#[test]
fn pending_filter_follows_git() {
    let mut ui = solution_in_git();
    let root = ui.home.join("projetos/Loja");
    fs::write(root.join("Loja.Api/Servicos/Frete.cs"), "class Frete { int Valor; }\n").unwrap();
    fs::write(root.join("Loja.Dominio/Novo.cs"), "class Novo {}\n").unwrap();
    ui.click("Filtros");
    ui.click("Alterações pendentes (Ctrl+[, P)");
    ui.wait_tree(
        "só as alterações pendentes",
        &["Solução Loja", "Loja.Api", "Servicos", "Frete.cs", "Loja.Dominio", "Novo.cs"],
    );
    ui.park_pointer();
    ui.shot("161-filtro-pendentes");

    // After a commit, the list follows.
    git(&root, &["add", "--all"]);
    git(&root, &["commit", "-m", "frete"]);
    // What coming back to the window does.
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| workspace.update(cx, |workspace, cx| workspace.refresh(cx)));
    ui.wait_seconds(20, "o filtro vazio depois do commit", |ui| ui.shows("Nenhum resultado."));
}

/// [`solution`] inside a Git repository with everything committed.
fn solution_in_git() -> Ui {
    let mut ui = files();
    let root = ui.home.join("projetos/Loja");
    git(&root, &["init", "--initial-branch=main"]);
    for (name, value) in [("user.name", "Teste"), ("user.email", "teste@exemplo.com")] {
        git(&root, &["config", name, value]);
    }
    fs::write(root.join(".gitignore"), "bin/\nobj/\n").unwrap();
    git(&root, &["add", "--all"]);
    git(&root, &["commit", "-m", "inicio"]);
    fs::write(root.join("Loja.Api/Servicos/Frete.cs"), "class Frete { int Valor; }\n").unwrap();
    fs::write(root.join("Loja.Dominio/Novo.cs"), "class Novo {}\n").unwrap();
    ui.open_solution(root.join("Loja.slnx"));
    ui
}

#[test]
fn open_files_filter_follows_the_tabs() {
    let mut ui = solution();
    ui.click("Loja.Api");
    ui.press("right");
    ui.wait_until("o projeto aberto", |ui| ui.shows("Program.cs"));
    ui.double_click("Program.cs");
    assert_eq!(ui.open_tabs(), 1);
    ui.act(ExplorerFilterOpen);
    ui.wait_tree("só os arquivos abertos", &["Solução Loja", "Loja.Api", "Program.cs"]);
    ui.act(CloseDocument);
    ui.wait_until("o filtro vazio", |ui| ui.shows("Nenhum resultado."));
    // The same key turns it off.
    ui.act(ExplorerFilterOpen);
    ui.wait_until("a árvore normal", |ui| ui.tree().contains(&"Loja.Dominio".to_string()));
}

#[test]
fn show_all_files_shows_build_output_in_gray_and_is_kept() {
    let mut ui = solution();
    ui.click("Loja.Api");
    ui.press("right");
    ui.wait_until("o projeto aberto", |ui| ui.shows("Program.cs"));
    assert!(!ui.tree().contains(&"bin".to_string()));

    ui.click("Mostrar todos os arquivos");
    ui.wait_until("bin e obj", |ui| {
        let tree = ui.tree();
        tree.contains(&"bin".to_string()) && tree.contains(&"obj".to_string())
    });
    let workspace = ui.workspace.clone();
    let hidden = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.explorer().read(cx).hidden_items()
    });
    assert_eq!(hidden.len(), 2);
    ui.park_pointer();
    ui.shot("162-mostrar-todos");
    ui.wait_until("a sessão guardada", |ui| {
        ui.saved_sessions().contains("\"show_all_files\": true")
    });
}

#[test]
fn sync_selects_the_active_file_even_with_its_folders_closed() {
    let mut ui = solution();
    ui.fill("explorer-search", "frete");
    ui.wait_until("o arquivo achado", |ui| ui.shows("Frete.cs"));
    ui.double_click("Frete.cs");
    assert_eq!(ui.open_tabs(), 1);
    ui.clear_search();
    ui.click("Recolher tudo");
    assert!(!ui.tree().contains(&"Frete.cs".to_string()));

    ui.act(ExplorerSyncActive);
    ui.wait_until("o arquivo ativo selecionado", |ui| {
        ui.selected_in_tree().as_deref() == Some("Frete.cs")
    });
}

#[test]
fn track_active_item_follows_the_tabs() {
    let mut ui = solution();
    ui.act(ToggleTrackActive);
    for name in ["frete", "cliente"] {
        ui.fill("explorer-search", name);
        let file = format!("{}.cs", if name == "frete" { "Frete" } else { "Cliente" });
        ui.wait_until("o arquivo achado", |ui| ui.shows(&file));
        ui.double_click(&file);
    }
    ui.clear_search();
    ui.wait_until("o último aberto", |ui| ui.selected_in_tree().as_deref() == Some("Cliente.cs"));
    // Closing the tab switches to the other one: the tree follows.
    ui.act(CloseDocument);
    ui.wait_until("o arquivo da aba ativa", |ui| {
        ui.selected_in_tree().as_deref() == Some("Frete.cs")
    });
}

#[test]
fn collapse_all_keeps_the_solution_and_the_projects() {
    let mut ui = solution();
    ui.click("Loja.Api");
    ui.press("right");
    ui.wait_until("o projeto aberto", |ui| ui.shows("Servicos"));
    ui.click("Servicos");
    ui.press("right");
    ui.wait_until("a pasta aberta", |ui| ui.shows("Frete.cs"));
    ui.click("Recolher tudo");
    assert_eq!(
        ui.tree(),
        [
            "Solução Loja",
            "Loja.Api",
            "Dependências",
            "Controllers",
            "Servicos",
            "Loja.Api.csproj",
            "Program.cs",
            "Loja.Dominio"
        ]
    );
}

#[test]
fn scope_to_this_back_forward_and_home() {
    let mut ui = solution();
    ui.click("Loja.Api");
    ui.press("right");
    ui.wait_until("o projeto aberto", |ui| ui.shows("Servicos"));

    ui.right_click("Servicos");
    ui.click("Escopo para este");
    ui.wait_tree("a árvore com escopo", &["Servicos", "Frete.cs", "PedidoServico.cs"]);
    ui.park_pointer();
    ui.shot("163-escopo-para-este");

    // The search stays inside the scope.
    ui.fill("explorer-search", "pedido");
    ui.wait_tree("a busca no escopo", &["Servicos", "PedidoServico.cs"]);
    ui.clear_search();
    ui.wait_tree("o escopo de novo", &["Servicos", "Frete.cs", "PedidoServico.cs"]);

    // Back, forward and home: the tree starts from the solution again.
    let is_whole = |tree: Vec<String>| tree.first().map(String::as_str) == Some("Solução Loja");
    ui.click("Voltar");
    assert!(is_whole(ui.tree()));
    assert!(ui.tree().contains(&"Loja.Dominio".to_string()));
    ui.click("Avançar");
    assert_eq!(ui.tree(), ["Servicos", "Frete.cs", "PedidoServico.cs"]);
    ui.click("Início");
    assert!(is_whole(ui.tree()));
}
