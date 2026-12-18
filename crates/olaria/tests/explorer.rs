//! Right-click menu of the "Soluções" tree (OLARIA-011).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

mod common;

use common::Ui;
use olaria::{actions::CloseDocument, views::editor::Clip};

impl Ui {
    /// Creates `Loja.Cli` through the UI and closes `Program.cs`, so its name is only in the tree.
    fn project_without_tabs(&mut self) {
        self.click("Criar um projeto");
        self.fill("name", "Loja.Cli");
        self.fill("solution", "Loja");
        self.click("Criar projeto");
        self.act(CloseDocument);
        assert_eq!(self.open_tabs(), 0);
    }

    fn open_tabs(&mut self) -> usize {
        let workspace = self.workspace.clone();
        self.with(|_, cx| match workspace.read(cx).editor() {
            Some(editor) => editor.read(cx).documents().count(),
            None => 0,
        })
    }

    fn selected_in_tree(&mut self) -> Option<String> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor()?.read(cx);
            editor.explorer().read(cx).selected_label(cx)
        })
    }
}

impl Ui {
    /// Adds `Modelos/Pedido.cs` and an empty `Servicos` to `Loja.Cli` and shows them in the tree.
    fn project_with_models(&mut self) -> std::path::PathBuf {
        self.project_without_tabs();
        let project = self.home.join("projetos/Loja/Loja.Cli");
        std::fs::create_dir(project.join("Modelos")).unwrap();
        std::fs::create_dir(project.join("Servicos")).unwrap();
        std::fs::write(project.join("Modelos/Pedido.cs"), "class Pedido\n{\n}\n").unwrap();
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor
                .update(cx, |editor, cx| editor.explorer().update(cx, |tree, cx| tree.reload(cx)));
        });
        self.settle();
        project
    }

    fn is_cut(&mut self) -> bool {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            matches!(editor.explorer().read(cx).clipboard(), Some(Clip::Cut(_)))
        })
    }
}

#[test]
fn cut_and_paste_moves_the_open_file_with_its_breakpoint() {
    let mut ui = Ui::new();
    let project = ui.project_with_models();
    let workspace = ui.workspace.clone();
    ui.click("Modelos");
    ui.press("right");
    ui.double_click("Pedido.cs");
    let old = project.join("Modelos/Pedido.cs");
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |editor, cx| editor.toggle_breakpoint(&old, 1, cx));
    });

    ui.right_click("Pedido.cs");
    ui.click("Recortar");
    assert!(ui.is_cut());
    ui.shot("104-recortado-esmaecido");
    // Pasting where it already is only takes the mark off.
    ui.click("Pedido.cs");
    assert!(ui.is_cut());
    ui.press("ctrl-v");
    assert!(old.is_file());
    assert!(!ui.is_cut());
    ui.press("ctrl-x");
    ui.press("escape");
    assert!(!ui.is_cut());

    ui.press("ctrl-x");
    ui.right_click("Servicos");
    ui.click("Colar");
    let new = project.join("Servicos/Pedido.cs");
    assert!(new.is_file() && !old.exists());
    assert!(!ui.is_cut());
    let (path, points) = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        let panel = editor.documents().next().unwrap().read(cx);
        let points: Vec<_> =
            editor.debugger().read(cx).breakpoints().iter().map(|p| p.path.clone()).collect();
        (panel.document().path().to_path_buf(), points)
    });
    assert_eq!(path, new);
    assert_eq!(points, std::slice::from_ref(&new));
    assert_eq!(ui.open_tabs(), 1);
    assert_eq!(ui.selected_in_tree().as_deref(), Some("Pedido.cs"));
    ui.shot("105-movido-para-servicos");
}

#[test]
fn a_move_conflict_can_keep_both() {
    let mut ui = Ui::new();
    let project = ui.project_with_models();
    std::fs::write(project.join("Servicos/Pedido.cs"), "// outro\n").unwrap();
    ui.click("Modelos");
    ui.press("right");
    ui.click("Pedido.cs");
    ui.press("ctrl-x");
    ui.right_click("Servicos");
    ui.click("Colar");
    assert!(ui.shows("Mover Pedido.cs"));
    ui.shot("106-conflito-ao-mover");
    ui.click("Manter os dois");
    assert_eq!(std::fs::read_to_string(project.join("Servicos/Pedido.cs")).unwrap(), "// outro\n");
    assert!(project.join("Servicos/Pedido - Cópia.cs").is_file());
    assert!(!project.join("Modelos/Pedido.cs").exists());
    assert_eq!(ui.selected_in_tree().as_deref(), Some("Pedido - Cópia.cs"));
}

#[test]
fn replace_asks_before_closing_a_tab_with_unsaved_changes() {
    let mut ui = Ui::new();
    let project = ui.project_with_models();
    std::fs::write(project.join("Servicos/Pedido.cs"), "// outro\n").unwrap();
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |editor, cx| editor.explorer().update(cx, |tree, cx| tree.reload(cx)));
    });
    ui.settle();
    ui.click("Servicos");
    ui.press("right");
    ui.double_click("Pedido.cs");
    ui.type_text("// não salvo ");
    ui.click("Servicos");
    ui.press("left");
    ui.click("Modelos");
    ui.press("right");
    ui.click("Pedido.cs");
    ui.press("ctrl-x");
    ui.right_click("Servicos");
    ui.click("Colar");
    ui.click("Substituir");
    // The replaced file has a tab with unsaved text: a second question, and "Cancelar" keeps all.
    assert!(ui.shows("Alterações não salvas"));
    ui.shot("107-substituir-alteracoes-nao-salvas");
    ui.click("Cancelar");
    assert!(project.join("Modelos/Pedido.cs").is_file());
    assert_eq!(std::fs::read_to_string(project.join("Servicos/Pedido.cs")).unwrap(), "// outro\n");
    assert_eq!(ui.open_tabs(), 1);

    ui.right_click("Servicos");
    ui.click("Colar");
    ui.click("Substituir");
    ui.click("Substituir");
    assert!(!project.join("Modelos/Pedido.cs").exists());
    assert_eq!(
        std::fs::read_to_string(project.join("Servicos/Pedido.cs")).unwrap(),
        "class Pedido\n{\n}\n"
    );
    assert_eq!(ui.open_tabs(), 0);
}

#[test]
fn paste_on_the_solution_node_pastes_next_to_the_sln() {
    let mut ui = Ui::new();
    ui.project_without_tabs();
    let solution_dir = ui.home.join("projetos/Loja");
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |editor, cx| editor.explorer().update(cx, |tree, cx| tree.reload(cx)));
    });
    ui.settle();

    ui.click("Program.cs");
    ui.press("ctrl-c");
    ui.right_click("Solução Loja");
    assert!(ui.shows("Colar"));
    ui.click("Colar");
    assert!(solution_dir.join("Program.cs").is_file());
    ui.shot("104-colar-na-solucao");
}
