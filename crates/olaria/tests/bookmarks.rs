//! Bookmarks and the Task List (OLARIA-037).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf};

use common::Ui;
use gpui_kit::{
    Entity, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
    test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _},
};
use olaria::views::editor::{BookmarkRow, DocumentPanel, TaskScope};
use olaria_core::editing::{bookmarks::Bookmarks, tasks::Priority};

fn pedido() -> String {
    let mut text = String::from("namespace Loja;\n\npublic class Pedido\n{\n");
    for method in 0..8 {
        text.push_str(&format!("    public int Parte{method}(int total)\n    {{\n"));
        text.push_str("        return total * 2;\n    }\n\n");
    }
    text.push_str("}\n");
    text
}

impl Ui {
    fn open_shop() -> Self {
        let mut ui = Self::new();
        let home = ui.home.clone();
        fs::write(home.join("Loja.csproj"), "<Project Sdk=\"Microsoft.NET.Sdk\" />").unwrap();
        fs::write(home.join("Pedido.cs"), pedido()).unwrap();
        fs::write(home.join("Cliente.cs"), "namespace Loja;\n\npublic class Cliente\n{\n}\n")
            .unwrap();
        ui.open_solution(home.join("Loja.csproj"));
        ui
    }

    fn panel(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    fn active_file(&mut self) -> String {
        let panel = self.panel();
        self.with(|_, cx| {
            let path = panel.read(cx).document().path();
            path.file_name().unwrap().to_string_lossy().into_owned()
        })
    }

    fn cursor_line(&mut self) -> u32 {
        let panel = self.panel();
        self.with(|_, cx| panel.read(cx).cursor(cx).0 - 1)
    }

    fn go_to_line(&mut self, line: u32) {
        let panel = self.panel();
        self.with(|window, cx| panel.update(cx, |panel, cx| panel.go_to((line, 0), window, cx)));
        self.settle();
    }

    fn bookmarks(&mut self) -> Bookmarks {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.bookmarks().read(cx).bookmarks().clone()
        })
    }

    fn lines_of(&mut self, file: &str) -> Vec<(u32, bool)> {
        let path = self.home.join(file);
        self.bookmarks().lines_in(&path)
    }

    /// Drags the element with one name onto the one with another.
    fn drag(&mut self, from: &str, to: &str) {
        let (start, end) = self.with(|window, _| {
            let start = window.find_by_label(from).bounds().center();
            (start, window.find_by_label(to).bounds().center())
        });
        self.with(|window, cx| {
            let button = MouseButton::Left;
            window.pointer_move(start, None, cx);
            let down =
                MouseDownEvent { button, position: start, click_count: 1, ..Default::default() };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
            for step in 1..=4 {
                let position = start + (end - start) * (step as f32 / 4.);
                let event =
                    MouseMoveEvent { position, pressed_button: Some(button), ..Default::default() };
                window.dispatch_event(PlatformInput::MouseMove(event), cx);
            }
            let up = MouseUpEvent { button, position: end, click_count: 1, ..Default::default() };
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        });
        self.settle();
    }

    /// A taller bottom dock, so the prints show the whole list.
    fn tall_bottom_dock(&mut self) {
        let workspace = self.workspace.clone();
        self.with(|window, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor.update(cx, |editor, cx| {
                let size = gpui_kit::px(360.);
                editor.resize_dock(
                    gpui_kit::component::dock::DockPlacement::Bottom,
                    size,
                    window,
                    cx,
                );
            });
        });
        self.settle();
    }

    fn tasks(&mut self) -> Vec<(String, u32, Priority)> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            let rows = editor.task_list().read(cx).shown().to_vec();
            let name = |path: &PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
            rows.iter()
                .map(|row| (name(&row.item.path), row.item.line, row.item.priority))
                .collect()
        })
    }

    fn task_texts(&mut self) -> Vec<String> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.task_list().read(cx).shown().iter().map(|row| row.item.text.clone()).collect()
        })
    }
}

#[test]
fn bookmarks_follow_edits_go_between_files_and_come_back() {
    let mut ui = Ui::open_shop();
    ui.double_click("Pedido.cs");
    ui.go_to_line(6);
    ui.press("ctrl-k ctrl-k");
    ui.go_to_line(7);
    ui.press("f9");
    assert_eq!(ui.lines_of("Pedido.cs"), [(6, true)]);
    let panel = ui.panel();
    assert_eq!(ui.with(|_, cx| panel.read(cx).overview_lines().bookmarks), [6]);
    ui.go_to_line(16);
    ui.press("ctrl-k ctrl-k");
    ui.shot("270-indicador-na-margem");

    // Two lines typed above move them, and deleting the line takes the bookmark to the next one.
    ui.go_to_line(0);
    ui.with(|window, cx| window.input("// a\n// b\n", cx));
    ui.settle();
    assert_eq!(ui.lines_of("Pedido.cs"), [(8, true), (18, true)]);
    ui.go_to_line(8);
    ui.press("ctrl-shift-l");
    assert_eq!(ui.lines_of("Pedido.cs"), [(8, true), (17, true)]);

    ui.double_click("Cliente.cs");
    ui.go_to_line(2);
    ui.press("ctrl-k ctrl-k");
    // Cliente.cs comes before Pedido.cs; the last one goes around to the first.
    ui.press("ctrl-k ctrl-n");
    assert_eq!((ui.active_file(), ui.cursor_line()), ("Pedido.cs".into(), 8));
    ui.press("ctrl-k ctrl-n");
    assert_eq!(ui.cursor_line(), 17);
    ui.press("ctrl-k ctrl-n");
    assert_eq!((ui.active_file(), ui.cursor_line()), ("Cliente.cs".into(), 2));
    ui.press("ctrl-k ctrl-p");
    assert_eq!((ui.active_file(), ui.cursor_line()), ("Pedido.cs".into(), 17));

    // The window: disable one, rename one in place, a folder and drag into it.
    ui.press("ctrl-k ctrl-w");
    ui.tall_bottom_dock();
    assert!(ui.shows("Indicador1 Pedido.cs linha 9"));
    ui.click("Habilitar Indicador1");
    assert_eq!(ui.lines_of("Pedido.cs"), [(8, false), (17, true)]);
    ui.press("ctrl-k ctrl-n");
    assert_eq!((ui.active_file(), ui.cursor_line()), ("Cliente.cs".into(), 2));
    ui.press("ctrl-k ctrl-n");
    assert_eq!(ui.cursor_line(), 17);

    ui.press("ctrl-k ctrl-w");
    ui.click("Indicador2 Pedido.cs linha 18");
    ui.press("f2");
    ui.with(|window, cx| {
        window.press("ctrl-a", cx);
        window.input("Validar total", cx);
        window.press("enter", cx);
    });
    ui.settle();
    assert!(ui.shows("Validar total Pedido.cs linha 18"));

    ui.click("Nova pasta");
    ui.with(|window, cx| {
        window.press("ctrl-a", cx);
        window.input("Revisar", cx);
        window.press("enter", cx);
    });
    ui.settle();
    assert!(ui.shows("Pasta Revisar"));
    ui.drag("Validar total Pedido.cs linha 18", "Pasta Revisar");
    let in_folder = ui.bookmarks();
    let moved = in_folder.items.iter().find(|b| b.name == "Validar total").unwrap();
    assert_eq!(moved.folder.as_deref(), Some("Revisar"));
    ui.shot("271-janela-indicadores");

    // Renaming the file takes the bookmarks along; reopening brings them back.
    let workspace = ui.workspace.clone();
    let (from, to) = (ui.home.join("Cliente.cs"), ui.home.join("Clientes.cs"));
    fs::rename(&from, &to).unwrap();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |editor, cx| editor.remap_paths(&from, &to, cx));
    });
    ui.settle();
    assert_eq!(ui.lines_of("Clientes.cs"), [(2, true)]);
    ui.wait_until("a sessão com os indicadores", |ui| ui.saved_sessions().contains("Revisar"));

    let mut ui = ui.crash_and_reopen();
    let home = ui.home.clone();
    ui.open_solution(home.join("Loja.csproj"));
    ui.settle();
    assert_eq!(ui.lines_of("Pedido.cs"), [(8, false), (17, true)]);
    assert_eq!(ui.lines_of("Clientes.cs"), [(2, true)]);
    assert_eq!(ui.bookmarks().folders, ["Revisar"]);

    ui.press("ctrl-k ctrl-l");
    ui.click("Sim");
    assert!(ui.bookmarks().is_empty());
}

#[test]
fn task_list_finds_comments_conflicts_and_new_tokens() {
    let mut ui = Ui::new();
    let home = ui.home.clone();
    fs::write(home.join("Loja.csproj"), "<Project Sdk=\"Microsoft.NET.Sdk\" />").unwrap();
    fs::write(
        home.join("Pedido.cs"),
        "namespace Loja;\n\n// TODO: validar estoque antes de salvar\npublic class Pedido\n{\n    \
         const string Aviso = \"TODO: não é tarefa\";\n    /* HACK: contorno do bug do driver */\n    \
         // REVISAR: nomes dos campos\n}\n",
    )
    .unwrap();
    fs::write(home.join("Banco.cs"), "// undone migrar para o EF\nclass Banco {}\n").unwrap();
    fs::write(home.join("notas.txt"), "<<<<<<< HEAD\nnosso\n=======\ndeles\n>>>>>>> outra\n")
        .unwrap();
    ui.open_solution(home.join("Loja.csproj"));
    ui.press("ctrl-\\ ctrl-t");
    ui.tall_bottom_dock();
    ui.wait_until("a varredura", |ui| ui.tasks().len() == 6);
    // The merge conflict first: high priority goes on top.
    assert_eq!(
        ui.tasks(),
        [
            ("notas.txt".into(), 0, Priority::High),
            ("notas.txt".into(), 2, Priority::High),
            ("notas.txt".into(), 4, Priority::High),
            ("Banco.cs".into(), 0, Priority::Normal),
            ("Pedido.cs".into(), 2, Priority::Normal),
            ("Pedido.cs".into(), 6, Priority::Normal),
        ]
    );
    assert!(!ui.task_texts().iter().any(|text| text.contains("não é tarefa")));
    ui.shot("272-lista-de-tarefas");

    // The columns take the width they are given, and the less useful one leaves a narrow window.
    let divider = ui.bounds("Largura da coluna Arquivo").center();
    let before = ui.bounds("Ordenar por Arquivo").left();
    ui.drag_between(divider, divider - gpui_kit::point(gpui_kit::px(90.), gpui_kit::px(0.)));
    assert!(before - ui.bounds("Ordenar por Arquivo").left() > gpui_kit::px(50.));
    ui.resize(700., 800.);
    assert!(ui.shows("Ordenar por Arquivo") && !ui.shows("Ordenar por Projeto"));
    ui.shot("962-tarefas-estreita");
    ui.resize(1440., 900.);

    // A new token, from the panel, scans the solution again.
    ui.click("Tokens");
    ui.with(|window, cx| window.input("REVISAR", cx));
    ui.click("Adicionar");
    ui.wait_until("o token novo", |ui| ui.tasks().len() == 7);
    assert!(ui.task_texts().contains(&"REVISAR: nomes dos campos".to_owned()));
    ui.shot("273-token-novo");
    ui.click("Tokens");

    // Search, sort and the scope.
    let workspace = ui.workspace.clone();
    let list = ui.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).task_list().clone());
    ui.with(|window, cx| list.update(cx, |list, cx| list.set_search("hack", window, cx)));
    assert_eq!(ui.task_texts(), ["HACK: contorno do bug do driver"]);
    ui.with(|window, cx| list.update(cx, |list, cx| list.set_search("", window, cx)));
    ui.click("Ordenar por Linha");
    assert_eq!(ui.tasks().last().unwrap().1, 7);

    // Double click goes to the line; editing the file updates its tasks alone.
    ui.click("Ordenar por Descrição");
    assert_eq!(ui.task_texts()[3], "HACK: contorno do bug do driver");
    ui.with(|window, cx| list.update(cx, |list, cx| list.set_search("validar", window, cx)));
    ui.double_click("TODO: validar estoque antes de salvar, Pedido.cs linha 3");
    assert_eq!(ui.active_file(), "Pedido.cs");
    assert_eq!(ui.cursor_line(), 2);
    ui.with(|window, cx| list.update(cx, |list, cx| list.set_search("", window, cx)));
    ui.with(|_, cx| list.update(cx, |list, cx| list.set_scope(TaskScope::CurrentDocument, cx)));
    ui.settle();
    assert_eq!(ui.tasks().len(), 3);
    ui.go_to_line(4);
    ui.with(|window, cx| window.input("// todo: novo item\n", cx));
    ui.settle();
    ui.wait_until("a tarefa nova", |ui| ui.tasks().len() == 4);
    assert!(ui.task_texts().contains(&"todo: novo item".to_owned()));
}

#[test]
fn deleting_a_selected_bookmark_folder_takes_its_bookmarks() {
    let mut ui = Ui::open_shop();
    ui.double_click("Pedido.cs");
    ui.press("ctrl-k ctrl-k");
    ui.press("ctrl-k ctrl-w");
    ui.click("Nova pasta");
    ui.press("enter");
    ui.drag("Indicador1 Pedido.cs linha 1", "Pasta Pasta1");
    ui.click("Pasta Pasta1");
    let workspace = ui.workspace.clone();
    let selected = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.bookmarks_panel().read(cx).selected().cloned()
    });
    assert_eq!(selected, Some(BookmarkRow::Folder("Pasta1".into())));
    ui.click("Excluir");
    assert!(ui.bookmarks().is_empty());
    assert!(ui.bookmarks().folders.is_empty());
}
