//! Comparing two files outside Git (OLARIA-040).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::fs;

use common::Ui;
use gpui_kit::{Entity, component::diff::DiffMode, test::TestWindowExt as _};
use olaria::{
    actions::CompareWithSaved,
    views::editor::{DiffPanel, DiffSource},
};

fn pedido(total: &str, extra: bool) -> String {
    let mut text = String::from("namespace Loja;\n\npublic class Pedido\n{\n");
    text.push_str(&format!("    public decimal Total {{ get; set; }} = {total};\n\n"));
    for method in 0..6 {
        text.push_str(&format!("    public int Parte{method}(int valor)\n    {{\n"));
        text.push_str("        return valor * 2;\n    }\n\n");
    }
    if extra {
        text.push_str("    public bool Pago { get; set; }\n");
    }
    text.push_str("}\n");
    text
}

impl Ui {
    fn open_shop() -> Self {
        let mut ui = Self::new();
        let home = ui.home.clone();
        fs::write(home.join("Loja.csproj"), "<Project Sdk=\"Microsoft.NET.Sdk\" />").unwrap();
        fs::write(home.join("Pedido.cs"), pedido("0m", false)).unwrap();
        // Another total, a new property and a change only in spaces.
        let v2 = pedido("10m", true).replace("return valor * 2;", "return valor  *  2;");
        let v2 = v2.replacen("return valor  *  2;", "return valor * 2;", 5);
        fs::write(home.join("PedidoV2.cs"), v2).unwrap();
        fs::write(home.join("logo.png"), [0x89, b'P', b'N', b'G', 0, 0, 0, 1]).unwrap();
        ui.open_solution(home.join("Loja.csproj"));
        ui
    }

    fn diff(&mut self) -> Option<Entity<DiffPanel>> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).diff().cloned())
    }

    fn diff_source(&mut self) -> Option<DiffSource> {
        let diff = self.diff()?;
        Some(self.with(|_, cx| diff.read(cx).source().clone()))
    }

    fn diff_title(&mut self) -> String {
        let diff = self.diff().unwrap();
        self.with(|_, cx| diff.read(cx).title_text())
    }

    fn changes(&mut self) -> usize {
        let diff = self.diff().unwrap();
        self.with(|_, cx| diff.read(cx).change_count())
    }

    fn query(&mut self, text: &str) {
        self.with(|window, cx| window.input(text, cx));
        self.settle();
    }

    /// "Comparar com…" on the file `from` in the tree, choosing a file by typing `query`.
    fn compare_from_tree(&mut self, from: &str, query: &str) {
        self.right_click(from);
        self.click("Comparar com...");
        self.query(query);
    }
}

#[test]
fn compares_two_files_chosen_from_the_tree() {
    let mut ui = Ui::open_shop();
    ui.compare_from_tree("Pedido.cs", "v2");
    assert!(ui.shows("Comparar Pedido.cs com..."));
    assert!(ui.shows("Procurar"));
    ui.park_pointer();
    ui.shot("300-comparar-com");
    ui.press("enter");
    ui.wait_until("a comparação", |ui| ui.diff().is_some() && ui.shows("3 diferenças"));
    let (left, right) = (ui.home.join("Pedido.cs"), ui.home.join("PedidoV2.cs"));
    assert_eq!(
        ui.diff_source(),
        Some(DiffSource::Files { left: left.clone(), right: right.clone(), ignore_space: false })
    );
    assert_eq!(ui.diff_title(), "Pedido.cs ↔ PedidoV2.cs");
    ui.park_pointer();
    ui.shot("301-comparacao-lado-a-lado");

    // Changes only in spaces stop counting.
    ui.click("Ignorar espaços");
    ui.wait_until("a comparação sem espaços", |ui| ui.shows("2 diferenças"));

    // In line, as Visual Studio's "Em linha".
    ui.click("Em linha");
    let diff = ui.diff().unwrap();
    assert_eq!(ui.with(|_, cx| diff.read(cx).mode(cx)), DiffMode::Unified);
    ui.click("Próxima diferença");
    ui.press("f8");
    ui.press("shift-f8");
    ui.park_pointer();
    ui.shot("302-comparacao-em-linha");

    // "Abrir" opens the file of that side.
    ui.click("Abrir PedidoV2.cs");
    ui.wait_until("o arquivo aberto", |ui| ui.shows("PedidoV2.cs"));
    let workspace = ui.workspace.clone();
    let active = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.active().map(|panel| panel.read(cx).document().path().to_path_buf())
    });
    assert_eq!(active, Some(right.clone()));

    // Unsaved text goes in, and saving makes the comparison again.
    ui.type_text("// rascunho\n");
    ui.compare_from_tree("Pedido.cs", "v2");
    ui.press("enter");
    ui.wait_until("a comparação com o texto não salvo", |ui| {
        ui.diff_title() == "Pedido.cs ↔ PedidoV2.cs (não salvo)" && ui.changes() == 4
    });
    // The tab with the file is still the active document.
    let panel =
        ui.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone());
    ui.with(|window, cx| panel.update(cx, |panel, cx| panel.focus(window, cx)));
    ui.press("ctrl-s");
    ui.wait_until("a comparação depois de salvar", |ui| {
        ui.diff_title() == "Pedido.cs ↔ PedidoV2.cs" && ui.changes() == 4
    });
}

#[test]
fn compare_with_saved_version_and_binary_files() {
    let mut ui = Ui::open_shop();
    ui.double_click("Pedido.cs");
    // Without changes there is nothing to compare.
    ui.act(CompareWithSaved);
    assert!(ui.diff().is_none());

    ui.type_text("// novo\n");
    ui.act(CompareWithSaved);
    ui.wait_until("a versão salva", |ui| ui.diff().is_some());
    assert_eq!(ui.diff_source(), Some(DiffSource::Disk(ui.home.join("Pedido.cs"))));
    assert_eq!(ui.diff_title(), "Pedido.cs (disco e edição)");

    // A binary file gives a notice instead of lines.
    ui.compare_from_tree("logo.png", "pedido.cs");
    ui.press("enter");
    ui.wait_until("o aviso de binário", |ui| {
        ui.shows("logo.png é um arquivo binário e não é comparado linha a linha.")
    });

    // Escape gives up choosing.
    ui.compare_from_tree("Pedido.cs", "v2");
    ui.press("escape");
    assert!(!ui.shows("Comparar Pedido.cs com..."));
    assert!(ui.shows("logo.png é um arquivo binário e não é comparado linha a linha."));
}
