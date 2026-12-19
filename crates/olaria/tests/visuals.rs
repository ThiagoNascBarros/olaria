//! Visual aids of the code (OLARIA-038): pairs, wrap, spaces, references and column guides.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf, time::Instant};

use common::Ui;
use gpui_kit::{Context, Entity, Window};
use olaria::{
    actions::{ToggleColumnGuide, ToggleTrailingWhitespace},
    views::editor::DocumentPanel,
};
use olaria_core::config::settings::Settings;

const PEDIDO: &str = "namespace Loja;\n\npublic class Pedido\n{\n    private decimal total;\n\n    \
                      public void Somar(decimal[] itens)\n    {\n        foreach (var item in itens)\n        \
                      {\n            total = total + Arredondar(item * (1 + Taxa(itens[0])));\n        \
                      }\n        Console.WriteLine($\"Total: {total} (com taxa)\");\n    }\n\n    \
                      // Um parêntese (solto no comentário não conta.\n    \
                      private decimal Taxa(decimal valor) => valor > 100 ? 0.1m : 0m;\n\n    \
                      private static decimal Arredondar(decimal valor) => Math.Round(valor, 2);\n}\n";

impl Ui {
    /// A project with `Pedido.cs` open.
    fn open_order(text: &str) -> Self {
        let mut ui = Self::new();
        fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
        fs::write(ui.order(), text).unwrap();
        ui.open_solution(ui.home.join("Loja.csproj"));
        ui.double_click("Pedido.cs");
        ui
    }

    fn order(&self) -> PathBuf {
        self.home.join("Pedido.cs")
    }

    fn panel(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    fn on_panel<R>(
        &mut self,
        act: impl FnOnce(&mut DocumentPanel, &mut Window, &mut Context<DocumentPanel>) -> R,
    ) -> R {
        let panel = self.panel();
        self.with(|window, cx| panel.update(cx, |panel, cx| act(panel, window, cx)))
    }

    /// Puts the cursor at a line and column, starting at 0.
    fn put_cursor(&mut self, at: (u32, u32)) {
        self.on_panel(|panel, window, cx| panel.go_to(at, window, cx));
        self.settle();
    }

    /// Byte offset of the cursor.
    fn offset(&mut self) -> usize {
        let panel = self.panel();
        self.with(|_, cx| panel.read(cx).editor().read(cx).cursor())
    }

    /// Keys pressed one after the other, before the pending shortcut times out.
    fn chord(&mut self, keys: &str) {
        self.with(|window, cx| {
            for key in keys.split(' ') {
                gpui_kit::test::TestWindowExt::press(window, key, cx);
            }
        });
        self.settle();
    }

    fn settings(&mut self) -> Settings {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).settings().clone())
    }
}

#[test]
fn pairs_are_found_outside_strings_and_comments_and_ctrl_bracket_jumps() {
    let mut ui = Ui::open_order(PEDIDO);
    let panel = ui.panel();
    let (pairs, orphans) = ui.with(|_, cx| {
        let brackets = panel.read(cx).brackets();
        (brackets.pairs.len(), brackets.orphans.len())
    });
    // The `(` of the comment and of the string do not count, the interpolation hole does.
    assert_eq!((pairs, orphans), (14, 0));
    let depths: Vec<_> =
        ui.with(|_, cx| panel.read(cx).brackets().pairs.iter().map(|p| p.depth).collect());
    assert!(depths.contains(&5), "{depths:?}");

    // Cursor right before `(1 + ...`: the pair is highlighted and Ctrl+] goes to the other end.
    let line = PEDIDO.lines().nth(10).unwrap();
    let column = line.find("(1").unwrap() as u32;
    ui.put_cursor((10, column));
    let open = ui.offset();
    let matched = ui.with(|_, cx| panel.read(cx).brackets().at_cursor(open)).unwrap();
    assert_eq!(matched.open, open);
    ui.shot("280-pares-coloridos");
    ui.press("ctrl-]");
    assert_eq!(ui.offset(), matched.close);
    ui.press("ctrl-]");
    assert_eq!(ui.offset(), open);

    // Ctrl+] no longer indents, and Ctrl+[ does nothing; Tab still indents.
    let text = |ui: &mut Ui| {
        let panel = ui.panel();
        ui.with(|_, cx| panel.read(cx).text(cx).to_string())
    };
    ui.press("ctrl-[");
    assert_eq!(text(&mut ui), PEDIDO);

    // A pair left open is an orphan.
    ui.put_cursor((0, 0));
    ui.type_text("(");
    ui.settle();
    let orphans = ui.with(|_, cx| panel.read(cx).brackets().orphans.clone());
    assert_eq!(orphans, [0]);
    ui.shot("284-par-orfao");
}

#[test]
fn word_wrap_is_per_tab_and_whitespace_is_global() {
    let long = format!("class A\n{{\n    // {}\n\tvar x = 1;   \n}}\n", "palavra ".repeat(40));
    let mut ui = Ui::open_order(&long);
    let panel = ui.panel();
    let wraps = |ui: &mut Ui| ui.with(|_, cx| panel.read(cx).word_wrap());
    assert!(!wraps(&mut ui));
    ui.chord("ctrl-e ctrl-w");
    assert!(wraps(&mut ui));
    // The option for new tabs did not change.
    assert!(!ui.settings().editor.all.word_wrap);
    ui.press("alt-z");
    assert!(!wraps(&mut ui));
    ui.press("alt-z");

    ui.chord("ctrl-r ctrl-w");
    assert!(ui.settings().editor.all.show_whitespace);
    ui.act(ToggleTrailingWhitespace);
    assert!(ui.settings().editor.all.highlight_trailing_whitespace);
    ui.shot("281-quebra-e-espacos");

    ui.chord("ctrl-r ctrl-w");
    assert!(!ui.settings().editor.all.show_whitespace);

    // The menu shows the state of the tab.
    ui.click("Editar");
    ui.click("Avançado");
    assert!(ui.shows("Quebra automática de linha"));
    assert!(ui.shows("Ir para o par"));
    ui.click("Exibir espaço em branco (Ctrl+R, Ctrl+W)");
    assert!(ui.settings().editor.all.show_whitespace);
    ui.click("Editar");
    ui.click("Avançado");
    ui.shot("285-menu-avancado");
    ui.press("escape");
}

#[test]
fn occurrences_of_the_symbol_are_highlighted_and_ctrl_shift_arrows_walk_them() {
    let mut ui = Ui::open_order(PEDIDO);
    let line = PEDIDO.lines().nth(10).unwrap();
    let column = line.find("total").unwrap() as u32 + 2;
    ui.put_cursor((10, column));
    // The highlight waits for the cursor to stop.
    ui.settle();
    let panel = ui.panel();
    let found: Vec<_> =
        ui.with(|_, cx| panel.read(cx).references().iter().map(|r| r.range.start).collect());
    let expected: Vec<_> = PEDIDO
        .match_indices("total")
        .filter(|(at, _)| !PEDIDO[at + 5..].starts_with(|c: char| c.is_alphanumeric()))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(found, expected);
    ui.shot("282-referencias");

    let start = ui.offset() - 2;
    ui.press("ctrl-shift-down");
    let next = expected.iter().find(|at| **at > start).copied().unwrap();
    assert_eq!(ui.offset(), next);
    ui.press("ctrl-shift-up");
    assert_eq!(ui.offset(), start);

    // Away from any symbol, nothing stays highlighted.
    ui.put_cursor((1, 0));
    ui.settle();
    assert!(ui.with(|_, cx| panel.read(cx).references().is_empty()));
}

#[test]
fn column_guides_come_from_the_editorconfig_or_the_option() {
    let mut ui = Ui::new();
    fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
    let rules = "root = true\n[*.cs]\nguidelines = 80, 120\n";
    fs::write(ui.home.join(".editorconfig"), rules).unwrap();
    let wide = format!("class A\n{{\n    // {}\n}}\n", "x".repeat(130));
    fs::write(ui.home.join("Pedido.cs"), &wide).unwrap();
    fs::write(ui.home.join("notas.txt"), "texto\n").unwrap();
    ui.open_solution(ui.home.join("Loja.csproj"));
    ui.double_click("Pedido.cs");
    let panel = ui.panel();
    assert_eq!(ui.with(|_, cx| panel.read(cx).column_guides().to_vec()), [80, 120]);
    ui.shot("283-guias-de-coluna");

    // The option applies to files without `guidelines`, in tabs already open.
    ui.double_click("notas.txt");
    let notes = ui.panel();
    assert!(ui.with(|_, cx| notes.read(cx).column_guides().is_empty()));
    ui.act(ToggleColumnGuide(100));
    assert_eq!(ui.with(|_, cx| notes.read(cx).column_guides().to_vec()), [100]);
    assert_eq!(ui.settings().editor.all.column_guides, [100]);
    // The `.editorconfig` still wins in the C# file.
    assert_eq!(ui.with(|_, cx| panel.read(cx).column_guides().to_vec()), [80, 120]);
    ui.act(ToggleColumnGuide(100));
    assert!(ui.with(|_, cx| notes.read(cx).column_guides().is_empty()));
}

#[test]
fn a_file_with_ten_thousand_lines_stays_fluid() {
    let body = "        total = total + Arredondar(item * (1 + Taxa(itens[0])));\n".repeat(10_000);
    let text = format!("class A\n{{\n    void M()\n    {{\n{body}    }}\n}}\n");
    let mut ui = Ui::open_order(&text);
    ui.act(ToggleTrailingWhitespace);
    ui.chord("ctrl-r ctrl-w");
    ui.chord("ctrl-e ctrl-w");
    let panel = ui.panel();
    let pairs = ui.with(|_, cx| panel.read(cx).brackets().pairs.len());
    assert_eq!(pairs, 3 + 40_000);

    // Typing and moving around in the middle of the file.
    ui.put_cursor((5_000, 20));
    let started = Instant::now();
    for _ in 0..10 {
        ui.type_text("(");
        ui.press("backspace");
        ui.press("down");
    }
    let elapsed = started.elapsed();
    // Debug build, in a shared machine: generous, but catches a full redraw of every pair per key.
    assert!(elapsed.as_secs_f32() < 20., "{elapsed:?}");
}
