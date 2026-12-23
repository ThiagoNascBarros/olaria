//! "Informações de Parâmetro" (OLARIA-041) with a made-up language server.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, rc::Rc};

use anyhow::Result;
use common::Ui;
use gpui_kit::{App, Entity, Task, component::input::Rope};
use olaria::views::editor::{DocumentPanel, signature_help::SignatureSource};
use olaria_core::language::signature::SignatureHelp;
use serde_json::json;

/// Two overloads inside the last open parenthesis, like a server would answer.
struct Fake;

impl SignatureSource for Fake {
    fn signature_help(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut App,
    ) -> Option<Task<Result<Option<SignatureHelp>>>> {
        let before = text.slice(..offset).to_string();
        let call = before.rfind('(').map(|open| &before[open..]).filter(|call| !call.contains(')'));
        let help = call.map(|call| {
            let label = "decimal Aplicar(decimal valor, decimal taxa)";
            let parameters = json!([
                {"label": "decimal valor", "documentation": "O valor sem desconto."},
                {"label": "decimal taxa", "documentation": "A taxa, de 0 a 1."},
            ]);
            json!({
                "signatures": [
                    {"label": label, "parameters": parameters},
                    {"label": format!("{label}?"), "parameters": parameters},
                ],
                "activeSignature": 0,
                "activeParameter": call.matches(',').count(),
            })
        });
        Some(Task::ready(Ok(help.and_then(|help| SignatureHelp::parse(&help)))))
    }
}

fn open() -> Ui {
    let mut ui = Ui::new();
    fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
    fs::write(ui.home.join("Pedido.cs"), "\n\n\n\n\n\n\n\n").unwrap();
    ui.open_solution(ui.home.join("Loja.csproj"));
    ui.double_click("Pedido.cs");
    let panel = ui.panel();
    ui.with(|_, cx| panel.update(cx, |panel, _| panel.set_signature_source(Some(Rc::new(Fake)))));
    ui.press("ctrl-end");
    ui
}

impl Ui {
    fn panel(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    /// The overload shown and its parameter in bold.
    fn parameter_info(&mut self) -> Option<(usize, String)> {
        self.settle();
        let panel = self.panel();
        self.with(|_, cx| {
            let help = panel.read(cx).signature_help()?;
            let signature = help.current();
            Some((help.selected, signature.label[signature.active.clone()?].to_owned()))
        })
    }

    fn line(&mut self) -> u32 {
        let panel = self.panel();
        self.with(|_, cx| panel.read(cx).cursor(cx).0)
    }
}

#[test]
fn typing_a_call_shows_its_parameters_until_it_closes() {
    let mut ui = open();
    ui.type_text("Aplicar");
    assert_eq!(ui.parameter_info(), None);
    ui.type_text("(");
    assert_eq!(ui.parameter_info(), Some((0, "decimal valor".into())));
    assert!(
        ui.shows("Informações de Parâmetro, 1 de 2: decimal Aplicar(decimal valor, decimal taxa)")
    );
    ui.type_text("10, ");
    assert_eq!(ui.parameter_info(), Some((0, "decimal taxa".into())));
    ui.type_text("1)");
    assert_eq!(ui.parameter_info(), None);
}

#[test]
fn arrows_change_the_overload_and_escape_closes() {
    let mut ui = open();
    ui.type_text("Aplicar(");
    ui.settle();
    let line = ui.line();
    ui.press("down");
    assert_eq!(ui.parameter_info(), Some((1, "decimal valor".into())));
    assert_eq!(ui.line(), line);
    // The choice stays while the same call is typed.
    ui.type_text("10,");
    assert_eq!(ui.parameter_info(), Some((1, "decimal taxa".into())));
    ui.press("up");
    assert_eq!(ui.parameter_info(), Some((0, "decimal taxa".into())));

    ui.press("escape");
    assert_eq!(ui.parameter_info(), None);
    ui.press("up");
    assert_eq!(ui.line(), line - 1);
    // Before the parenthesis the editor closed by itself.
    ui.press("ctrl-end");
    ui.press("left");
    ui.press("ctrl-shift-space");
    assert_eq!(ui.parameter_info(), Some((0, "decimal taxa".into())));
}

#[test]
fn deleting_does_not_open_it() {
    let mut ui = open();
    ui.type_text("Aplicar(1");
    ui.settle();
    ui.press("escape");
    ui.press("backspace");
    assert_eq!(ui.parameter_info(), None);
}

#[test]
fn accented_letters_before_the_cursor_are_fine() {
    let mut ui = open();
    ui.type_text("Preço é");
    assert_eq!(ui.parameter_info(), None);
}
