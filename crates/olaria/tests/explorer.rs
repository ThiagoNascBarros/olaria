//! Right-click menu of the "Soluções" tree (OLARIA-011).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use common::Ui;
use olaria::{actions::CloseDocument, views::editor::Ready};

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

#[test]
fn right_click_on_a_file_selects_it_and_offers_open() {
    let mut ui = Ui::new();
    ui.project_without_tabs();

    ui.right_click("Program.cs");
    ui.shot("80-menu-de-contexto-arquivo");
    assert_eq!(ui.selected_in_tree().as_deref(), Some("Program.cs"));
    assert!(ui.shows("Abrir"));
    // Only "Abrir" is ready in this delivery: the other commands stay hidden.
    assert!(!ui.shows("Excluir"));
    assert!(!ui.shows("Renomear"));

    ui.click("Abrir");
    assert_eq!(ui.open_tabs(), 1);
    assert!(!ui.shows("Abrir"));
}

#[test]
fn nodes_without_ready_commands_open_no_menu() {
    let mut ui = Ui::new();
    ui.project_without_tabs();

    ui.right_click("Loja.Cli");
    assert_eq!(ui.selected_in_tree().as_deref(), Some("Loja.Cli"));
    assert!(!ui.shows("Abrir"));
    assert!(!ui.shows("Remover da solução"));
    assert!(!ui.shows("Recompilar"));
}

#[test]
fn keyboard_opens_the_menu_of_the_selected_node() {
    let mut ui = Ui::new();
    ui.project_without_tabs();
    ui.click("Program.cs");

    ui.press("shift-f10");
    assert!(ui.shows("Abrir"));
    ui.press("escape");
    assert!(!ui.shows("Abrir"));

    ui.press("menu");
    assert!(ui.shows("Abrir"));
    ui.shot("81-menu-pelo-teclado");
    ui.press("escape");

    ui.press("enter");
    assert_eq!(ui.open_tabs(), 1);
}

#[test]
fn shortcuts_of_unready_commands_do_nothing() {
    let mut ui = Ui::new();
    ui.project_without_tabs();
    ui.click("Program.cs");

    for keys in ["f2", "delete", "ctrl-c", "ctrl-x", "ctrl-v", "ctrl-shift-a"] {
        ui.press(keys);
        assert_eq!(ui.open_tabs(), 0, "{keys}");
        assert!(ui.home.join("projetos/Loja/Loja.Cli/Program.cs").exists(), "{keys}");
        assert_eq!(ui.selected_in_tree().as_deref(), Some("Program.cs"), "{keys}");
    }
}

/// The final layout of each menu, with every command on, as the next features will leave it.
#[test]
fn full_menus_follow_the_visual_studio_order() {
    let mut ui = Ui::new();
    ui.project_without_tabs();
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let explorer = workspace.read(cx).editor().unwrap().read(cx).explorer().clone();
        explorer.update(cx, |explorer, cx| explorer.set_ready(Ready::all(), cx));
    });

    ui.right_click("Solução Loja");
    assert!(ui.shows("Configurar projetos de inicialização..."));
    ui.shot("82-menu-completo-solucao");
    ui.press("escape");

    ui.right_click("Loja.Cli");
    assert!(ui.shows("Definir como projeto de inicialização"));
    ui.shot("83-menu-completo-projeto");
    ui.press("escape");

    ui.right_click("Program.cs");
    assert!(ui.shows("Excluir"));
    ui.shot("84-menu-completo-arquivo");
}

/// "Adicionar > Novo item..." with the quick-add name: creates the folder, the class with its
/// namespace, opens the tab and selects the file in the tree (OLARIA-012).
#[test]
fn new_item_creates_the_class_and_opens_it() {
    let mut ui = Ui::new();
    ui.project_without_tabs();

    ui.right_click("Loja.Cli");
    assert!(ui.shows("Adicionar"));
    ui.press("escape");
    ui.click("Loja.Cli");
    ui.press("ctrl-shift-a");
    assert!(ui.shows("Buscar modelo"));
    ui.shot("85-novo-item");

    ui.fill("new-item-name", "Modelos/Pedido");
    ui.press("enter");

    let file = ui.home.join("projetos/Loja/Loja.Cli/Modelos/Pedido.cs");
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text, "namespace Loja.Cli.Modelos;\n\ninternal class Pedido\n{\n}\n");
    assert!(!ui.shows("Buscar modelo"));
    assert_eq!(ui.open_tabs(), 1);
    assert_eq!(ui.selected_in_tree().as_deref(), Some("Pedido.cs"));
    ui.shot("86-novo-item-criado");
}

#[test]
fn new_item_refuses_an_existing_name() {
    let mut ui = Ui::new();
    ui.project_without_tabs();
    ui.click("Loja.Cli");
    ui.press("ctrl-shift-a");

    ui.fill("new-item-name", "Program.cs");
    ui.press("enter");

    assert!(ui.shows("Buscar modelo"), "o diálogo continua aberto");
    ui.shot("87-novo-item-nome-existente");
    let program = ui.home.join("projetos/Loja/Loja.Cli/Program.cs");
    assert!(std::fs::read_to_string(program).unwrap().contains("Hello, World!"));
}

#[test]
fn new_folder_is_named_in_the_tree_and_selected() {
    let mut ui = Ui::new();
    ui.project_without_tabs();

    ui.right_click("Loja.Cli");
    ui.click("Adicionar");
    ui.click("Nova pasta");
    // No window: the field is in the tree, with the suggested name.
    assert!(ui.shows("Nome"));
    assert!(!ui.shows("Cancelar"));
    ui.park_pointer();
    ui.shot("88-nova-pasta");
    ui.type_text("Modelos");
    ui.press("enter");

    assert!(ui.home.join("projetos/Loja/Loja.Cli/Modelos").is_dir());
    assert!(!ui.shows("Nome"));
    assert_eq!(ui.selected_in_tree().as_deref(), Some("Modelos"));
    ui.shot("89-nova-pasta-criada");
}

#[test]
fn windows_warning_shows_in_the_field_without_blocking_enter() {
    let mut ui = Ui::new();
    ui.project_without_tabs();

    ui.right_click("Loja.Cli");
    ui.click("Adicionar");
    ui.click("Nova pasta");
    ui.type_text("CON");
    ui.park_pointer();
    ui.shot("93-nova-pasta-aviso-windows");
    ui.press("enter");
    assert!(ui.home.join("projetos/Loja/Loja.Cli/CON").is_dir());
    assert!(!ui.shows("Nome"));
}

#[test]
fn invalid_folder_name_keeps_the_field_and_escape_gives_up() {
    let mut ui = Ui::new();
    ui.project_without_tabs();
    let project = ui.home.join("projetos/Loja/Loja.Cli");
    std::fs::create_dir(project.join("Modelos")).unwrap();

    ui.right_click("Loja.Cli");
    ui.click("Adicionar");
    ui.click("Nova pasta");
    ui.type_text("Modelos");
    ui.press("enter");
    assert!(ui.shows("Nome"), "o nome repetido não fecha o campo");
    ui.shot("90-nova-pasta-nome-existente");

    ui.press("escape");
    assert!(!ui.shows("Nome"));
    let folders =
        std::fs::read_dir(&project).unwrap().filter(|e| e.as_ref().unwrap().path().is_dir());
    assert_eq!(folders.count(), 1, "Esc não cria nada");
}

#[test]
fn new_solution_folder_is_written_to_the_slnx() {
    let mut ui = Ui::new();
    ui.project_without_tabs();
    // As `dotnet new sln` writes it: one element per line.
    let file = ui.home.join("projetos/Loja/Loja.slnx");
    let before = "<Solution>\n  <Project Path=\"Loja.Cli/Loja.Cli.csproj\" />\n</Solution>\n";
    std::fs::write(&file, before).unwrap();

    ui.right_click("Solução Loja");
    ui.click("Adicionar");
    ui.click("Nova pasta de solução");
    ui.type_text("Testes");
    ui.shot("91-nova-pasta-de-solucao");
    ui.press("enter");

    let after = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        after,
        "<Solution>\n  <Project Path=\"Loja.Cli/Loja.Cli.csproj\" />\n  <Folder Name=\"/Testes/\" />\n</Solution>\n"
    );
    assert_eq!(ui.selected_in_tree().as_deref(), Some("Testes"));
    ui.shot("92-pasta-de-solucao-criada");
}
