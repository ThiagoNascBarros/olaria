//! Tabs, groups and division of the editor (OLARIA-033).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

mod common;

use std::{fs, path::PathBuf, time::Instant};

use common::Ui;
use gpui_kit::{Pixels, Point, Role, test::TestQueryExt as _};
use olaria::{
    actions::{
        CloseAllDocuments, CloseSolution, MoveToPreviousGroup, NewVerticalGroup, NewWindow,
        PromotePreview, SetTabOption, SplitDocument, TabOption, TogglePinTab,
    },
    views::editor::DocumentTab,
};
use olaria_core::config::settings::TabPlacement;

/// What the tests read of a tab.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tab {
    name: String,
    pinned: bool,
    preview: bool,
}

impl Ui {
    fn project(&self) -> PathBuf {
        self.home.join("projetos/Loja/Loja.Cli")
    }

    /// `Loja.Cli` with a few more files, and `Program.cs` open.
    fn project_with_files(&mut self) {
        self.click("Criar um projeto");
        self.fill("name", "Loja.Cli");
        self.fill("solution", "Loja");
        self.click("Criar projeto");
        let project = self.project();
        let code = |name: &str| format!("namespace Loja.Cli;\n\npublic class {name}\n{{\n}}\n");
        fs::write(project.join("Pedido.cs"), code("Pedido")).unwrap();
        fs::write(project.join("Cliente.cs"), code("Cliente")).unwrap();
        fs::write(project.join("Estoque.cs"), code("Estoque")).unwrap();
        fs::write(project.join("appsettings.json"), "{\n  \"Loja\": \"Olaria\"\n}\n").unwrap();
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor
                .update(cx, |editor, cx| editor.explorer().update(cx, |tree, cx| tree.reload(cx)));
        });
        self.settle();
    }

    /// The tabs of each group, left to right.
    fn groups(&mut self) -> Vec<Vec<Tab>> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            let groups = editor.groups(cx);
            groups
                .into_iter()
                .map(|group| {
                    editor
                        .group_tabs(group, cx)
                        .into_iter()
                        .map(|tab| match tab {
                            DocumentTab::Document(panel) => {
                                let panel = panel.read(cx);
                                Tab {
                                    name: panel.title().to_string(),
                                    pinned: panel.is_pinned(),
                                    preview: panel.is_preview(),
                                }
                            }
                            DocumentTab::View(view) => Tab {
                                name: view.read(cx).title(cx).to_string(),
                                pinned: false,
                                preview: false,
                            },
                        })
                        .collect()
                })
                .collect()
        })
    }

    fn names(&mut self) -> Vec<Vec<String>> {
        let groups = self.groups();
        groups.into_iter().map(|tabs| tabs.into_iter().map(|tab| tab.name).collect()).collect()
    }

    /// Where the tab with this name is.
    fn tab_position(&mut self, name: &str) -> Point<Pixels> {
        self.with(|window, _| {
            let tabs = window.find_all_by_role(Role::Tab);
            let tab = tabs.into_iter().find(|tab| tab.label() == Some(name));
            tab.unwrap_or_else(|| panic!("sem aba {name}")).bounds().center()
        })
    }

    fn click_tab(&mut self, name: &str) {
        let position = self.tab_position(name);
        self.click_at(position, 1);
    }

    fn active_text(&mut self) -> String {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.active().unwrap().read(cx).text(cx).to_string()
        })
    }
}

#[test]
fn single_click_previews_pinned_tabs_stay_left_and_close_all_keeps_them() {
    let mut ui = Ui::new();
    ui.project_with_files();
    ui.double_click("appsettings.json");
    ui.click_tab("Program.cs");
    ui.act(TogglePinTab);
    ui.click_tab("appsettings.json");
    ui.act(TogglePinTab);
    ui.double_click("Pedido.cs");
    ui.double_click("Cliente.cs");
    assert_eq!(ui.names(), [["Program.cs", "appsettings.json", "Pedido.cs", "Cliente.cs"]]);

    // A single click shows the file in the preview tab, on the right; the next one takes its place.
    ui.click("Loja.Cli.csproj");
    ui.click("Estoque.cs");
    let tabs = ui.groups().remove(0);
    assert_eq!(tabs.len(), 5);
    assert_eq!(tabs[4], Tab { name: "Estoque.cs".into(), pinned: false, preview: true });
    assert!(tabs[0].pinned && tabs[1].pinned && !tabs[2].pinned);
    ui.shot("230-abas-fixadas-e-visualizacao");

    // Editing the preview keeps it.
    ui.click_tab("Estoque.cs");
    ui.press("ctrl-home");
    ui.type_text("// estoque\n");
    assert!(!ui.groups()[0][4].preview);

    ui.act(PromotePreview);
    ui.press("ctrl-s");
    ui.act(CloseAllDocuments);
    assert_eq!(ui.names(), [["Program.cs", "appsettings.json"]]);
}

#[test]
fn tab_menu_has_the_visual_studio_items() {
    let mut ui = Ui::new();
    ui.project_with_files();
    ui.double_click("Pedido.cs");
    let position = ui.tab_position("Program.cs");
    ui.with(|window, cx| {
        use gpui_kit::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
        let button = MouseButton::Right;
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    });
    ui.settle();
    for item in [
        "Salvar Program.cs",
        "Fechar",
        "Fechar todos menos este",
        "Fechar todos os documentos",
        "Fechar todos à direita",
        "Fechar todos à esquerda",
        "Fixar aba",
        "Copiar caminho completo",
        "Abrir pasta que contém",
        "Novo Grupo de Guias Vertical",
        "Novo Grupo de Guias Horizontal",
        "Mover para o próximo grupo de guias",
        "Mover para o grupo de guias anterior",
        "Nova Janela",
        "Dividir",
    ] {
        assert!(ui.shows(item), "falta {item}");
    }
    ui.shot("234-menu-da-aba");
    ui.click("Fechar todos à direita");
    assert_eq!(ui.names(), [["Program.cs"]]);
}

#[test]
fn new_vertical_group_and_moving_back_closes_the_empty_group() {
    let mut ui = Ui::new();
    ui.project_with_files();
    ui.double_click("Pedido.cs");
    ui.double_click("Cliente.cs");
    ui.act(NewVerticalGroup);
    assert_eq!(ui.names(), [vec!["Program.cs", "Pedido.cs"], vec!["Cliente.cs"]]);
    // The next file opens in the group in use.
    ui.double_click("Estoque.cs");
    assert_eq!(ui.names()[1], ["Cliente.cs", "Estoque.cs"]);
    ui.shot("231-dois-grupos");

    ui.act(MoveToPreviousGroup);
    ui.click_tab("Cliente.cs");
    ui.act(MoveToPreviousGroup);
    assert_eq!(ui.names().len(), 1, "o grupo vazio fecha");
}

#[test]
fn split_and_new_window_show_the_same_text() {
    let mut ui = Ui::new();
    ui.project_with_files();
    ui.double_click("Pedido.cs");
    ui.act(SplitDocument);
    ui.press("ctrl-home");
    ui.type_text("// dividido\n");
    let workspace = ui.workspace.clone();
    let split_text = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        let panel = editor.active().unwrap().read(cx);
        assert!(panel.is_split());
        panel.text(cx).to_string()
    });
    assert!(split_text.starts_with("// dividido\n"));
    ui.shot("232-dividir");

    ui.act(NewWindow);
    assert_eq!(ui.names(), [["Program.cs", "Pedido.cs:1", "Pedido.cs:2"]]);
    // Typing in the second window changes the document; saving there saves it.
    ui.press("ctrl-end");
    ui.type_text("// janela 2\n");
    assert!(ui.active_text().ends_with("// janela 2\n"));
    ui.press("ctrl-s");
    let saved = fs::read_to_string(ui.project().join("Pedido.cs")).unwrap();
    assert!(saved.starts_with("// dividido\n") && saved.ends_with("// janela 2\n"), "{saved}");
}

#[test]
fn vertical_tabs_follow_the_option() {
    let mut ui = Ui::new();
    ui.project_with_files();
    ui.double_click("Pedido.cs");
    ui.double_click("Cliente.cs");
    ui.act(SetTabOption(TabOption::Placement(TabPlacement::Left)));
    let program = ui.tab_position("Program.cs");
    let pedido = ui.tab_position("Pedido.cs");
    assert_eq!(program.x, pedido.x, "as abas ficam uma embaixo da outra");
    assert!(pedido.y > program.y);
    ui.shot("233-abas-verticais");
}

#[test]
fn layout_comes_back_when_the_solution_reopens() {
    let mut ui = Ui::new();
    ui.project_with_files();
    ui.act(TogglePinTab);
    ui.double_click("Pedido.cs");
    ui.double_click("Cliente.cs");
    ui.act(NewVerticalGroup);
    ui.click("Estoque.cs");
    let before = ui.names();
    assert_eq!(before, [vec!["Program.cs", "Pedido.cs"], vec!["Cliente.cs", "Estoque.cs"]]);

    ui.act(CloseSolution);
    let solution = ui.home.join("projetos/Loja/Loja.slnx");
    ui.open_solution(solution);
    // The preview tab is not brought back.
    assert_eq!(ui.names(), [vec!["Program.cs", "Pedido.cs"], vec!["Cliente.cs"]]);
    assert!(ui.groups()[0][0].pinned);
}

/// Spike of the phase 1: mirroring an edit between two editors of a 10,000-line file.
#[test]
fn mirroring_a_large_file_is_fast() {
    let mut ui = Ui::new();
    ui.project_with_files();
    let big: String = (0..10_000).map(|line| format!("// linha {line}\n")).collect();
    fs::write(ui.project().join("Grande.cs"), &big).unwrap();
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |editor, cx| editor.explorer().update(cx, |tree, cx| tree.reload(cx)));
    });
    ui.settle();
    ui.double_click("Grande.cs");
    ui.act(SplitDocument);
    let start = Instant::now();
    ui.type_text("abc");
    let elapsed = start.elapsed();
    assert!(ui.active_text().starts_with("abc"));
    eprintln!("espelhar 3 teclas em 10 mil linhas: {elapsed:?}");
    assert!(elapsed.as_secs() < 5, "{elapsed:?}");
}
