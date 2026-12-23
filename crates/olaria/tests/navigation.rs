//! "Ir para Tudo", "Ir para linha" and Navigate backward/forward (OLARIA-034).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf};

use common::Ui;
use gpui_kit::test::TestWindowExt as _;

fn numbered(lines: usize) -> String {
    (1..=lines).map(|line| format!("// linha {line}\n")).collect()
}

impl Ui {
    /// A project with a few files; `Pedido.cs` is open.
    fn open_shop() -> Self {
        let mut ui = Self::new();
        fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
        fs::create_dir(ui.home.join("Servicos")).unwrap();
        fs::write(ui.home.join("Pedido.cs"), numbered(80)).unwrap();
        fs::write(ui.home.join("Servicos/PedidoServico.cs"), numbered(40)).unwrap();
        fs::write(ui.home.join("Servicos/PagamentoSeguro.cs"), numbered(10)).unwrap();
        fs::write(ui.home.join("Program.cs"), numbered(5)).unwrap();
        ui.open_solution(ui.home.join("Loja.csproj"));
        ui.double_click("Pedido.cs");
        ui
    }

    fn active_path(&mut self) -> PathBuf {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.active().unwrap().read(cx).document().path().to_path_buf()
        })
    }

    fn cursor(&mut self) -> (u32, u32) {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.active().unwrap().read(cx).cursor(cx)
        })
    }

    fn go_to_line(&mut self, line: &str) {
        self.press("ctrl-g");
        self.with(|window, cx| window.input(line, cx));
        self.settle();
        self.press("enter");
    }

    fn query(&mut self, text: &str) {
        self.with(|window, cx| window.input(text, cx));
        self.settle();
    }
}

#[test]
fn go_to_all_finds_files_by_initials() {
    let mut ui = Ui::open_shop();
    ui.press("ctrl-t");
    ui.query("PS");
    ui.shot("240-ir-para-tudo");
    assert!(ui.shows("PedidoServico.cs"));
    assert!(ui.shows("PagamentoSeguro.cs"));
    ui.press("enter");
    assert_eq!(ui.active_path(), ui.home.join("Servicos/PedidoServico.cs"));
}

#[test]
fn filter_buttons_and_prefixes_agree() {
    let mut ui = Ui::open_shop();
    ui.press("ctrl-t");
    ui.query("ped");
    ui.click("Filtro Tipos");
    // Without the C# server there are no types, and the box says why.
    assert!(ui.shows("O C# não está disponível: só arquivos são mostrados."));
    ui.click("Filtro Arquivos");
    assert!(ui.shows("PedidoServico.cs"));
    ui.press("escape");

    // Ctrl+P is the same box with the files filter.
    ui.press("ctrl-p");
    ui.query("servico:12");
    ui.press("enter");
    assert_eq!(ui.active_path(), ui.home.join("Servicos/PedidoServico.cs"));
    assert_eq!(ui.cursor(), (12, 1));
}

#[test]
fn arrows_preview_and_escape_goes_back() {
    let mut ui = Ui::open_shop();
    ui.go_to_line("30");
    ui.press("ctrl-t");
    ui.query("pagamento");
    ui.press("down");
    ui.press("up");
    assert_eq!(ui.active_path(), ui.home.join("Servicos/PagamentoSeguro.cs"));
    assert!(ui.shows("Ir para Tudo"), "a caixa continua aberta");
    ui.press("escape");
    assert_eq!(ui.active_path(), ui.home.join("Pedido.cs"));
    assert_eq!(ui.cursor(), (30, 1));
}

#[test]
fn go_to_line_checks_the_range() {
    let mut ui = Ui::open_shop();
    ui.press("ctrl-g");
    assert!(ui.shows("Número da linha (1 - 81):"));
    ui.with(|window, cx| window.input("90", cx));
    ui.press("enter");
    assert!(ui.shows("A linha deve estar entre 1 e 81."));
    ui.press("ctrl-a");
    ui.with(|window, cx| window.input("42:4", cx));
    ui.settle();
    ui.shot("243-ir-para-linha");
    ui.press("enter");
    assert_eq!(ui.cursor(), (42, 4));
    assert!(!ui.shows("Número da linha (1 - 81):"));
}

#[test]
fn navigate_backward_and_forward() {
    let mut ui = Ui::open_shop();
    ui.go_to_line("50");
    ui.go_to_line("52"); // A short move is editing, not a navigation.
    ui.press("ctrl-p");
    ui.query("servico:20");
    ui.press("enter");
    assert_eq!(ui.active_path(), ui.home.join("Servicos/PedidoServico.cs"));

    ui.click("Lista de Navegar para trás");
    ui.shot("242-navegar-lista");
    ui.press("escape");

    ui.press("alt-left");
    assert_eq!((ui.active_path(), ui.cursor()), (ui.home.join("Pedido.cs"), (52, 1)));
    ui.press("alt-left");
    assert_eq!(ui.cursor(), (1, 1));
    ui.press("alt-right");
    assert_eq!(ui.cursor(), (52, 1));
    ui.press("alt-right");
    assert_eq!(ui.active_path(), ui.home.join("Servicos/PedidoServico.cs"));
    assert_eq!(ui.cursor(), (20, 1));

    // Choosing a place in the list goes back several at once.
    ui.click("Lista de Navegar para trás");
    ui.click("Pedido.cs: 1");
    assert_eq!((ui.active_path(), ui.cursor()), (ui.home.join("Pedido.cs"), (1, 1)));
}

#[test]
fn history_follows_a_renamed_file() {
    let mut ui = Ui::open_shop();
    ui.go_to_line("60");
    ui.press("ctrl-p");
    ui.query("program");
    ui.press("enter");
    ui.click("Pedido.cs");
    ui.press("f2");
    ui.type_text("Encomenda");
    ui.press("enter");
    let to = ui.home.join("Encomenda.cs");
    assert!(to.exists());
    ui.press("ctrl-p");
    ui.query("program");
    ui.press("enter");
    ui.press("alt-left");
    assert_eq!(ui.active_path(), to);
    assert_eq!(ui.cursor(), (60, 1));
}

#[test]
fn scale_shortcuts_still_change_the_scale() {
    let mut ui = Ui::open_shop();
    let workspace = ui.workspace.clone();
    let scale = |ui: &mut Ui| ui.with(|_, cx| workspace.read(cx).settings().app_scale);
    let before = scale(&mut ui);
    ui.press("ctrl--");
    assert!(scale(&mut ui) < before);
    ui.press("ctrl-0");
    assert_eq!(scale(&mut ui), 100);
}
