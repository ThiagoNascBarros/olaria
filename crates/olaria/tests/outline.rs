//! Outlining and sticky scroll (OLARIA-031).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf};

use common::Ui;
use gpui_kit::{Entity, component::input::EditorState, test::TestWindowExt as _};
use olaria::views::editor::DocumentPanel;

fn service() -> String {
    let mut text = String::from(
        "using System;\nusing System.Linq;\n\nnamespace Loja.Servicos\n{\n    \
         /// <summary>\n    /// Serviço de pedidos.\n    /// </summary>\n    \
         public class PedidoServico\n    {\n        #region Campos\n        \
         private int total;\n        private string nome = \"\";\n        #endregion\n\n",
    );
    for method in ["Salvar", "Cancelar", "Enviar"] {
        text.push_str(&format!("        public void {method}(Pedido pedido)\n        {{\n"));
        for line in 0..12 {
            text.push_str(&format!("            total += {line};\n"));
        }
        text.push_str("        }\n\n");
    }
    text.push_str("    }\n}\n");
    text
}

impl Ui {
    fn open_service() -> Self {
        let mut ui = Self::new();
        fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
        fs::write(ui.service(), service()).unwrap();
        ui.open_solution(ui.home.join("Loja.csproj"));
        ui.double_click("PedidoServico.cs");
        ui
    }

    fn service(&self) -> PathBuf {
        self.home.join("PedidoServico.cs")
    }

    fn panel(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    fn editor(&mut self) -> Entity<EditorState> {
        let panel = self.panel();
        self.with(|_, cx| panel.read(cx).editor().clone())
    }

    /// Start lines of the collapsed regions.
    fn folded(&mut self) -> Vec<usize> {
        let editor = self.editor();
        self.with(|_, cx| {
            let folded = editor.read(cx).display_map().folded_ranges();
            folded.iter().map(|range| range.start_line).collect()
        })
    }

    fn candidates(&mut self) -> Vec<(usize, usize)> {
        let editor = self.editor();
        self.with(|_, cx| {
            let candidates = editor.read(cx).fold_candidates();
            candidates.iter().map(|range| (range.start_line, range.end_line)).collect()
        })
    }

    fn put_cursor(&mut self, at: (u32, u32)) {
        let panel = self.panel();
        self.with(|window, cx| panel.update(cx, |panel, cx| panel.go_to(at, window, cx)));
        self.settle();
    }
}

#[test]
fn csharp_regions_have_the_right_starts() {
    let mut ui = Ui::open_service();
    let candidates = ui.candidates();
    for expected in [(0, 2), (3, 65), (5, 8), (8, 64), (10, 14), (15, 30), (31, 46)] {
        assert!(candidates.contains(&expected), "{expected:?} em {candidates:?}");
    }
}

#[test]
fn collapse_to_definitions_and_toggle_all() {
    let mut ui = Ui::open_service();
    ui.put_cursor((20, 0));
    ui.press("ctrl-m ctrl-o");
    assert_eq!(ui.folded(), [5, 15, 31, 47]);
    ui.shot("210-recolher-ate-definicoes");
    ui.press("ctrl-m ctrl-l");
    assert!(ui.folded().is_empty(), "com algo recolhido, Ctrl+M Ctrl+L expande tudo");
    ui.press("ctrl-m ctrl-l");
    assert!(ui.folded().len() > 5);
}

#[test]
fn region_label_and_current_region_commands() {
    let mut ui = Ui::open_service();
    ui.put_cursor((11, 8));
    ui.press("ctrl-m ctrl-m");
    assert_eq!(ui.folded(), [10]);
    ui.shot("211-region-recolhida");
    ui.press("ctrl-m ctrl-m");
    assert!(ui.folded().is_empty());
    ui.put_cursor((20, 0));
    ui.press("ctrl-m ctrl-s");
    assert_eq!(ui.folded(), [15]);
    ui.press("ctrl-m ctrl-e");
    assert!(ui.folded().is_empty());
}

#[test]
fn hide_selection_makes_a_manual_region() {
    let mut ui = Ui::open_service();
    ui.put_cursor((17, 0));
    ui.with(|window, cx| (0..4).for_each(|_| window.press("shift-down", cx)));
    ui.press("ctrl-m ctrl-h");
    assert_eq!(ui.folded(), [17]);
    assert!(ui.candidates().contains(&(17, 22)));
    ui.put_cursor((17, 0));
    ui.press("ctrl-m ctrl-u");
    assert!(ui.folded().is_empty());
    assert!(!ui.candidates().contains(&(17, 22)));
}

#[test]
fn stop_outlining_and_start_again() {
    let mut ui = Ui::open_service();
    ui.press("ctrl-m ctrl-p");
    assert!(ui.candidates().is_empty());
    ui.press("ctrl-m ctrl-p");
    assert!(ui.candidates().contains(&(10, 14)));
}

#[test]
fn editing_above_keeps_the_fold_in_place() {
    let mut ui = Ui::open_service();
    ui.put_cursor((11, 8));
    ui.press("ctrl-m ctrl-m");
    ui.put_cursor((2, 0));
    ui.with(|window, cx| window.input("// novo\n// outro\n", cx));
    ui.settle();
    assert_eq!(ui.folded(), [12]);
    assert!(ui.candidates().contains(&(12, 16)));
}

#[test]
fn folds_come_back_with_the_session() {
    let mut ui = Ui::open_service();
    ui.put_cursor((20, 0));
    ui.press("ctrl-m ctrl-o");
    ui.wait_until("a sessão guardar as regiões", |ui| ui.saved_sessions().contains("\"folds\""));
    let mut ui = ui.crash_and_reopen();
    ui.open_solution(ui.home.join("Loja.csproj"));
    ui.settle();
    assert_eq!(ui.folded(), [5, 15, 31, 47]);
}

#[test]
fn sticky_scroll_shows_the_scopes() {
    let mut ui = Ui::open_service();
    ui.put_cursor((58, 0));
    ui.put_cursor((24, 0));
    let editor = ui.editor();
    // Scrolls so that line 22 is at the top.
    ui.with(|_, cx| {
        let height = editor.read(cx).line_height().unwrap();
        editor.update(cx, |editor, cx| {
            editor.set_scroll_y_f64(-f64::from(f32::from(height)) * 22.0, cx)
        });
    });
    ui.settle();
    assert!(ui.shows("Rolagem fixa: linha 4"), "namespace");
    assert!(ui.shows("Rolagem fixa: linha 9"), "classe");
    assert!(ui.shows("Rolagem fixa: linha 16"), "método");
    ui.shot("212-rolagem-fixa");
    ui.click("Rolagem fixa: linha 16");
    let panel = ui.panel();
    assert_eq!(ui.with(|_, cx| panel.read(cx).cursor(cx)), (16, 1));
}
