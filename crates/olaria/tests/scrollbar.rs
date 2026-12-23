//! Marks on the scrollbar and the map mode (OLARIA-035).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::Path, process::Command};

use common::Ui;
use gpui_kit::{
    Entity,
    component::input::EditorState,
    test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _},
};
use olaria::{
    actions::{SetMapWidth, SetScrollbarMode, ToggleScrollbarCursor},
    views::editor::{DocumentPanel, OverviewLines},
};
use olaria_core::config::settings::{MapWidth, ScrollbarMode};

fn git(folder: &Path, arguments: &[&str]) {
    let output = Command::new("git").current_dir(folder).args(arguments).output().unwrap();
    assert!(output.status.success(), "{arguments:?}: {output:?}");
}

fn program() -> String {
    let mut text = String::from("using System;\n\nnamespace Loja;\n\npublic class Pedido\n{\n");
    for method in 0..12 {
        text.push_str(&format!("    // Calcula a parte {method} do pedido.\n"));
        text.push_str(&format!("    public int Parte{method}(int total)\n    {{\n"));
        text.push_str("        var dobro = total * 2;\n        return dobro + 1;\n    }\n\n");
    }
    text.push_str("}\n");
    text
}

impl Ui {
    /// A committed solution whose file changed on disk before opening it.
    fn open_changed_file() -> Self {
        let mut ui = Self::new();
        let home = ui.home.clone();
        fs::write(home.join("Loja.csproj"), "<Project/>").unwrap();
        fs::write(home.join("Pedido.cs"), program()).unwrap();
        git(&home, &["init", "--initial-branch=main"]);
        for (name, value) in
            [("user.name", "Ana"), ("user.email", "ana@example.com"), ("commit.gpgsign", "false")]
        {
            git(&home, &["config", name, value]);
        }
        git(&home, &["add", "."]);
        git(&home, &["commit", "-m", "Início"]);
        let changed = program().replace("var dobro = total * 2;", "var dobro = total * 3;");
        let changed = changed.replacen("using System;\n", "using System;\nusing System.Linq;\n", 1);
        fs::write(home.join("Pedido.cs"), changed).unwrap();
        ui.open_solution(home.join("Loja.csproj"));
        ui.double_click("Pedido.cs");
        ui
    }

    fn panel(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    fn code(&mut self) -> Entity<EditorState> {
        let panel = self.panel();
        self.with(|_, cx| panel.read(cx).editor().clone())
    }

    fn marks(&mut self) -> OverviewLines {
        let panel = self.panel();
        self.with(|_, cx| panel.read(cx).overview_lines())
    }

    fn go_to_line(&mut self, line: u32) {
        let panel = self.panel();
        self.with(|window, cx| panel.update(cx, |panel, cx| panel.go_to((line, 0), window, cx)));
        self.settle();
    }

    fn scroll_y(&mut self) -> f64 {
        let code = self.code();
        self.with(|_, cx| code.read(cx).scroll_y_f64())
    }

    fn map_point(&mut self, fraction: f32) -> gpui_kit::Point<gpui_kit::Pixels> {
        self.with(|window, _| {
            let map = window.find_all_by_label("Mapa do arquivo");
            let bounds = map[0].bounds();
            gpui_kit::point(bounds.center().x, bounds.top() + bounds.size.height * fraction)
        })
    }
}

#[test]
fn bar_marks_changes_breakpoints_errors_and_the_cursor() {
    let mut ui = Ui::open_changed_file();
    ui.wait_until("as alterações do Git", |ui| !ui.marks().git.is_empty());
    let marks = ui.marks();
    // Line 2 was added and every "dobro" line changed since the commit.
    assert_eq!(marks.git.first(), Some(&(1, 2)));
    assert_eq!(marks.git.len(), 13);
    assert!(marks.unsaved.is_empty());

    ui.go_to_line(40);
    ui.with(|window, cx| window.input("// nova linha\n", cx));
    ui.wait_until("a marca de não salvo", |ui| ui.marks().unsaved == [(40, 41)]);
    ui.press("f9");
    let panel = ui.panel();
    let diagnostic = lsp_types::Diagnostic {
        range: lsp_types::Range::new(
            lsp_types::Position::new(70, 8),
            lsp_types::Position::new(70, 13),
        ),
        severity: Some(lsp_types::DiagnosticSeverity::ERROR),
        message: "erro de teste".into(),
        ..Default::default()
    };
    ui.with(|_, cx| panel.update(cx, |panel, cx| panel.set_diagnostics(vec![diagnostic], cx)));
    ui.settle();
    let marks = ui.marks();
    assert_eq!(marks.breakpoints, [41]);
    assert_eq!(marks.diagnostics, [70]);
    assert_eq!(marks.cursor, Some(41));
    ui.shot("250-rolagem-barra");

    ui.act(ToggleScrollbarCursor);
    assert_eq!(ui.marks().cursor, None);
}

#[test]
fn map_mode_draws_the_code_scrolls_and_previews() {
    let mut ui = Ui::open_changed_file();
    assert!(!ui.shows("Mapa do arquivo"));
    ui.act(SetScrollbarMode(ScrollbarMode::Map));
    ui.settle();
    assert!(ui.shows("Mapa do arquivo"));
    ui.shot("251-rolagem-mapa");

    assert_eq!(ui.scroll_y(), 0.);
    let point = ui.map_point(0.8);
    ui.click_at(point, 1);
    assert!(ui.scroll_y() < -100., "o clique no mapa rola até o ponto");

    let point = ui.map_point(0.3);
    ui.with(|window, cx| window.pointer_move(point, None, cx));
    ui.settle();
    assert!(ui.with(|window, _| window.try_find("olaria-minimap-preview").is_some()));
    ui.shot("252-rolagem-previa");

    ui.act(SetMapWidth(MapWidth::Wide));
    let wide =
        ui.with(|window, _| window.find_all_by_label("Mapa do arquivo")[0].bounds().size.width);
    ui.act(SetMapWidth(MapWidth::Narrow));
    let narrow =
        ui.with(|window, _| window.find_all_by_label("Mapa do arquivo")[0].bounds().size.width);
    assert!(wide > narrow);

    let mut ui = ui.crash_and_reopen();
    ui.open_solution(ui.home.join("Loja.csproj"));
    ui.double_click("Pedido.cs");
    assert!(ui.shows("Mapa do arquivo"), "a opção fica guardada");
    ui.act(SetScrollbarMode(ScrollbarMode::Bar));
    assert!(!ui.shows("Mapa do arquivo"));
}
