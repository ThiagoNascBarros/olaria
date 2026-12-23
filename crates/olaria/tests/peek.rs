//! "Espiar Definição" (OLARIA-042) without a language server.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::fs;

use common::Ui;
use gpui_kit::{Entity, component::input::RopeExt as _, test::TestQueryExt as _};
use olaria::views::editor::{DocumentPanel, PeekSource};
use olaria_core::editing::{document::Document, editorconfig::EditorStyle};

const PROGRAMA: &str = "um();\ndois();\ntres();\n";
const PEDIDO: &str = "namespace Loja;\n\npublic class Pedido\n{\n    int itens;\n}\n";
const TOTAL: &str = "namespace Loja;\n\npublic partial class Pedido { }\n";

fn open() -> Ui {
    let mut ui = Ui::new();
    fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
    fs::write(ui.home.join("Program.cs"), PROGRAMA).unwrap();
    fs::write(ui.home.join("Pedido.cs"), PEDIDO).unwrap();
    fs::write(ui.home.join("Total.cs"), TOTAL).unwrap();
    ui.open_solution(ui.home.join("Loja.csproj"));
    ui.double_click("Program.cs");
    ui.press("ctrl-home");
    ui.press("down");
    ui
}

impl Ui {
    fn panel(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    fn tab(&mut self, name: &str) -> Option<Entity<DocumentPanel>> {
        let (workspace, path) = (self.workspace.clone(), self.home.join(name));
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).find(&path, cx))
    }

    fn peek(&mut self, files: &[(&str, u32)]) {
        let sources = files
            .iter()
            .map(|(name, line)| {
                let open = self.tab(name);
                let path = self.home.join(name);
                let (document, text) = Document::open(&path).unwrap();
                let preview = text.lines().nth(*line as usize).unwrap().to_owned();
                let style = EditorStyle::for_file(&path);
                PeekSource { document, text, style, position: (*line, 0), preview, open }
            })
            .collect();
        let panel = self.panel();
        self.with(|window, cx| {
            DocumentPanel::show_peek(&panel, sources, window, cx);
        });
        self.settle();
    }

    /// The file, the text and the line of the open peek.
    fn peeked(&mut self) -> Option<(String, String, u32)> {
        let panel = self.panel();
        self.with(|_, cx| {
            let inner = panel.read(cx).peek()?.read(cx).panel()?.read(cx);
            Some((inner.name().to_string(), inner.text(cx).to_string(), inner.cursor(cx).0))
        })
    }

    fn cursor(&mut self) -> (u32, u32) {
        let panel = self.panel();
        self.with(|_, cx| panel.read(cx).cursor(cx))
    }

    /// Where the line below the cursor's starts, from the end of the cursor's.
    fn gap(&mut self) -> f32 {
        let panel = self.panel();
        self.with(|_, cx| {
            let editor = panel.read(cx).editor().read(cx);
            let text = editor.text();
            let line = text.offset_to_position(editor.cursor()).line as usize;
            let y = |line| {
                let at = text.line_start_offset(line);
                editor.range_to_bounds(&(at..at)).unwrap()
            };
            f32::from(y(line + 1).top() - y(line).bottom())
                / f32::from(editor.line_height().unwrap())
        })
    }
}

#[test]
fn the_definition_opens_between_the_lines() {
    let mut ui = open();
    ui.peek(&[("Pedido.cs", 2)]);
    assert_eq!(ui.gap(), 12.);
    assert_eq!(ui.peeked(), Some(("Pedido.cs".into(), PEDIDO.into(), 3)));
    let label = "Espiar Definição: Pedido.cs, linha 3";
    assert!(ui.shows(label));
    let (top, height, line_bottom, line_height) = {
        let panel = ui.panel();
        ui.with(|window, cx| {
            let bounds = window.find_by_label(label).bounds();
            let editor = panel.read(cx).editor().read(cx);
            let line = editor.range_to_bounds(&(6..6)).unwrap();
            (bounds.top(), bounds.size.height, line.bottom(), line.size.height)
        })
    };
    assert!(f32::from(top - line_bottom).abs() < 1.5, "{top} {line_bottom}");
    assert!(f32::from(height - line_height * 12.).abs() < 1.5);

    ui.press("escape");
    assert_eq!(ui.peeked(), None);
    assert_eq!(ui.gap(), 0.);
    assert_eq!(ui.cursor(), (2, 1));
    ui.type_text("x");
    assert_eq!(ui.cursor(), (2, 2));
}

#[test]
fn editing_the_peek_edits_the_file() {
    let mut ui = open();
    ui.peek(&[("Pedido.cs", 2)]);
    assert!(ui.tab("Pedido.cs").is_none());
    ui.press("home");
    ui.type_text("//");
    let edited = PEDIDO.replace("public", "//public");
    assert_eq!(ui.peeked().unwrap().1, edited);
    // The file is open behind, with something to save, and the peek is still in use.
    let tab = ui.tab("Pedido.cs").unwrap();
    assert!(ui.with(|_, cx| tab.read(cx).is_dirty() && tab.read(cx).text(cx) == edited));
    let active = ui.panel();
    assert_eq!(ui.with(|_, cx| active.read(cx).name()), "Program.cs");
    assert_eq!(ui.with(|_, cx| active.read(cx).text(cx)), PROGRAMA);
    // The commands on lines work on the peeked file, not on the one around it.
    ui.press("ctrl-l");
    assert_eq!(ui.peeked().unwrap().1, PEDIDO.replace("public class Pedido\n", ""));
    assert_eq!(ui.with(|_, cx| active.read(cx).text(cx)), PROGRAMA);
    ui.press("ctrl-s");
    let saved = fs::read_to_string(ui.home.join("Pedido.cs")).unwrap();
    assert_eq!(saved, PEDIDO.replace("public class Pedido\n", ""));
    assert!(!ui.with(|_, cx| tab.read(cx).is_dirty()));
}

#[test]
fn an_open_file_is_peeked_with_what_is_being_typed() {
    let mut ui = open();
    // The definition may be in the same file.
    ui.peek(&[("Program.cs", 2)]);
    ui.press("end");
    ui.type_text("//");
    let panel = ui.panel();
    let edited = PROGRAMA.replace("tres();", "tres();//");
    assert_eq!(ui.with(|_, cx| panel.read(cx).text(cx)), edited);
    // Lines added above take the peek with them.
    ui.press("ctrl-home");
    ui.press("ctrl-shift-enter");
    ui.press("escape");
    assert_eq!(ui.gap(), 0.);
}

#[test]
fn several_definitions_are_listed() {
    let mut ui = open();
    ui.peek(&[("Pedido.cs", 2), ("Total.cs", 2)]);
    assert!(ui.shows("Pedido.cs, linha 3: public class Pedido"));
    ui.shot("411-lista-sem-servidor");
    ui.press("down");
    assert_eq!(ui.peeked(), Some(("Total.cs".into(), TOTAL.into(), 3)));
    ui.press("up");
    assert_eq!(ui.peeked().unwrap().0, "Pedido.cs");
    ui.click("Total.cs, linha 3: public partial class Pedido { }");
    assert_eq!(ui.peeked().unwrap().0, "Total.cs");
    ui.press("escape");
    assert_eq!(ui.peeked(), None);
    assert_eq!(ui.cursor(), (2, 1));
}

#[test]
fn a_peek_inside_another_leaves_a_trail() {
    let mut ui = open();
    ui.peek(&[("Pedido.cs", 2)]);
    ui.peek(&[("Total.cs", 2)]);
    assert_eq!(ui.peeked().unwrap().0, "Total.cs");
    ui.click("Voltar à espiada 1: Pedido.cs");
    assert_eq!(ui.peeked().unwrap().0, "Pedido.cs");
    // From here, a new peek takes the place of what came after.
    for _ in 0..7 {
        ui.peek(&[("Total.cs", 2)]);
    }
    assert!(ui.shows("Voltar à espiada 4: Total.cs"));
    assert!(!ui.shows("Voltar à espiada 6: Total.cs"));
}

#[test]
fn the_peek_becomes_a_tab() {
    let mut ui = open();
    ui.peek(&[("Pedido.cs", 2)]);
    ui.press("ctrl-alt-home");
    let panel = ui.panel();
    assert_eq!(ui.with(|_, cx| panel.read(cx).name()), "Pedido.cs");
    assert_eq!(ui.cursor(), (3, 1));
    // The jump can be undone.
    ui.press("alt-left");
    let panel = ui.panel();
    assert_eq!(ui.with(|_, cx| panel.read(cx).name()), "Program.cs");
    assert_eq!(ui.cursor(), (2, 1));
    assert_eq!(ui.peeked(), None);
}

#[test]
fn a_click_in_the_peek_stays_in_it() {
    let mut ui = open();
    ui.peek(&[("Pedido.cs", 2)]);
    let place = {
        let panel = ui.panel();
        ui.with(|_, cx| {
            let peek = panel.read(cx).peek().unwrap().read(cx);
            let editor = peek.panel().unwrap().read(cx).editor().read(cx);
            let at = PEDIDO.find("itens").unwrap();
            editor.range_to_bounds(&(at..at + 1)).unwrap().center()
        })
    };
    ui.click_at(place, 1);
    assert_eq!(ui.peeked().unwrap().2, 5);
    assert_eq!(ui.cursor(), (2, 1));
}
