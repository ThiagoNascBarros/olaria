//! Find and replace: the quick bar in the editor and the replacement in many files.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf};

use common::Ui;
use gpui_kit::{Entity, component::dock::DockPlacement, px, test::TestWindowExt as _};
use olaria::{
    actions::UndoReplaceInFiles,
    views::editor::{DocumentPanel, QuickScope, QuickStatus},
};
use olaria_core::editing::search::SearchQuery;

const PEDIDO: &str = "namespace Loja;\n\npublic class Pedido\n{\n    public PedidoItem[] Itens { get; set; } = [];\n    public PedidoStatus Status { get; set; }\n    public static Pedido Novo() => new();\n}\n";

impl Ui {
    /// A solution with `Pedido.cs` open and two other files closed.
    fn open_orders() -> Self {
        let mut ui = Self::new();
        fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
        fs::write(ui.home.join("Pedido.cs"), PEDIDO).unwrap();
        fs::write(ui.home.join("Api.cs"), "// pedido\nvar pedido = Pedido.Novo();\n").unwrap();
        fs::write(ui.home.join("Servico.cs"), "class Servico { Pedido Atual; }\r\n").unwrap();
        ui.open_solution(ui.home.join("Loja.csproj"));
        ui.double_click("Pedido.cs");
        ui
    }

    fn path(&self, name: &str) -> PathBuf {
        self.home.join(name)
    }

    fn active(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    fn text(&mut self) -> String {
        let panel = self.active();
        self.with(|_, cx| panel.read(cx).text(cx).to_string())
    }

    fn status(&mut self) -> QuickStatus {
        let panel = self.active();
        self.with(|_, cx| {
            let bar = panel.read(cx).quick_find().unwrap().clone();
            bar.read(cx).status().clone()
        })
    }

    fn selected(&mut self) -> String {
        let panel = self.active();
        self.with(|_, cx| panel.read(cx).editor().read(cx).selected_text().to_string())
    }

    fn select(&mut self, range: std::ops::Range<usize>) {
        let panel = self.active();
        self.with(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.focus(window, cx);
                panel.editor().update(cx, |editor, cx| editor.set_selected_range(range, cx));
            });
        });
        self.settle();
    }

    /// Types into the focused field.
    fn type_here(&mut self, text: &str) {
        self.with(|window, cx| window.input(text, cx));
        self.settle();
    }

    fn preview(&mut self, query: SearchQuery, replacement: &str) {
        let workspace = self.workspace.clone();
        self.with(|window, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor.update(cx, |editor, cx| {
                editor.show_replace_preview(&query, replacement, QuickScope::Solution, window, cx);
            });
        });
        self.wait_until("a prévia aparecer", |ui| ui.shows("Aplicar substituição"));
    }
}

fn count(current: usize, total: usize) -> QuickStatus {
    QuickStatus::Count { current, total }
}

#[test]
fn quick_find_counts_highlights_and_navigates() {
    let mut ui = Ui::open_orders();
    let start = PEDIDO.find("Pedido").unwrap();
    ui.select(start + 2..start + 2);

    ui.press("ctrl-f");
    assert_eq!(ui.status(), count(1, 4), "a palavra do cursor vira a busca");
    assert_eq!(ui.selected(), "Pedido");
    ui.press("f3");
    ui.press("f3");
    ui.shot("220-localizar-rapido");
    assert_eq!(ui.status(), count(3, 4));
    ui.press("shift-f3");
    assert_eq!(ui.status(), count(2, 4));
    ui.press("f3");
    ui.press("f3");
    ui.press("f3");
    assert_eq!(ui.status(), count(1, 4), "volta ao início depois da última");

    ui.press("alt-w");
    assert_eq!(ui.status(), count(1, 2), "palavra inteira ignora PedidoItem e PedidoStatus");
    ui.press("escape");
    let panel = ui.active();
    assert!(ui.with(|_, cx| panel.read(cx).quick_find().is_none()));
    assert_eq!(ui.selected(), "Pedido", "o cursor fica na ocorrência");
}

#[test]
fn quick_replace_with_regex_and_preserve_case_is_one_undo() {
    let mut ui = Ui::open_orders();
    ui.select(0..0);
    ui.press("ctrl-h");
    ui.press("alt-e");
    ui.press("alt-c");
    ui.type_here(r"Pedido(\w*)");
    assert_eq!(ui.status(), count(1, 4));
    ui.with(|window, cx| window.click("quick-replace-text", cx));
    ui.type_here("encomenda$1");
    ui.press("alt-v");
    ui.shot("221-substituir-rapido");

    ui.press("alt-r");
    let text = ui.text();
    assert!(text.contains("public class Encomenda\n"), "preserva a maiúscula: {text}");
    ui.press("alt-a");
    assert_eq!(ui.status(), QuickStatus::Replaced(3));
    let text = ui.text();
    assert!(text.contains("EncomendaItem[]") && text.contains("EncomendaStatus Status"), "{text}");
    assert!(!text.contains("Pedido"));

    ui.press("escape");
    ui.press("ctrl-z");
    let text = ui.text();
    assert!(text.contains("PedidoItem") && text.contains("static Pedido Novo"), "um passo só");
    assert!(text.contains("class Encomenda\n"), "a troca anterior fica");
}

#[test]
fn selection_scope_limits_the_matches() {
    let mut ui = Ui::open_orders();
    let start = PEDIDO.find("    public PedidoItem").unwrap();
    let end = PEDIDO.find("    public static").unwrap();
    ui.select(start..end);
    ui.press("ctrl-f");
    let panel = ui.active();
    let scope = ui.with(|_, cx| panel.read(cx).quick_find().unwrap().read(cx).scope());
    assert_eq!(scope, QuickScope::Selection, "várias linhas selecionadas viram o escopo");
    ui.type_here("Pedido");
    assert_eq!(ui.status(), count(1, 2));
}

#[test]
fn invalid_regex_is_explained_and_finds_nothing() {
    let mut ui = Ui::open_orders();
    ui.press("ctrl-f");
    ui.press("alt-e");
    ui.type_here("Pedido(");
    let QuickStatus::Error(message) = ui.status() else { panic!("deveria mostrar o erro") };
    assert!(message.contains("coluna 7"), "{message}");
    assert_eq!(
        &*message,
        "Expressão regular inválida perto de `(` (coluna 7): parêntese sem fechar."
    );
    let panel = ui.active();
    assert!(ui.with(|_, cx| panel.read(cx).quick_matches().is_empty()));
}

#[test]
fn replace_in_files_previews_applies_the_checked_and_undoes() {
    let mut ui = Ui::open_orders();
    // Unsaved text of the open tab is what gets replaced.
    ui.select(0..0);
    ui.type_here("// Pedido não salvo\n");
    let query = SearchQuery {
        text: r"Pedido(\w*)".into(),
        regex: true,
        match_case: true,
        ..Default::default()
    };
    ui.preview(query, "Encomenda$1");
    assert!(ui.shows("Substituir em Api.cs"));
    let workspace = ui.workspace.clone();
    let first = ui.with(|_, cx| {
        let find = workspace.read(cx).editor().unwrap().read(cx).find_panel().clone();
        let plan = find.read(cx).preview_plan().unwrap().clone();
        let file = plan.files.iter().find(|file| file.path.ends_with("Pedido.cs")).unwrap().clone();
        (file.edits[0].line, file.edits[0].before.clone())
    });
    assert_eq!(first, (0, "Pedido".to_owned()), "o texto da aba entra na prévia");
    ui.click("Substituir na linha 2");
    // A taller bottom dock so the print shows every file of the preview.
    ui.with(|window, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |editor, cx| {
            editor.resize_dock(DockPlacement::Bottom, px(620.), window, cx)
        });
    });
    ui.shot("222-substituir-em-arquivos");

    ui.click("Aplicar substituição");
    ui.wait_until("gravar os fechados", |ui| {
        fs::read_to_string(ui.path("Servico.cs")).unwrap().contains("Encomenda")
    });
    assert_eq!(
        fs::read_to_string(ui.path("Servico.cs")).unwrap(),
        "class Servico { Encomenda Atual; }\r\n"
    );
    let api = fs::read_to_string(ui.path("Api.cs")).unwrap();
    assert_eq!(api, "// pedido\nvar pedido = Pedido.Novo();\n", "a linha desmarcada fica");
    let open = ui.text();
    assert!(open.starts_with("// Encomenda não salvo\n") && open.contains("class Encomenda\n"));
    assert_eq!(
        fs::read_to_string(ui.path("Pedido.cs")).unwrap(),
        PEDIDO,
        "aba aberta fica só suja"
    );
    let panel = ui.active();
    assert!(ui.with(|_, cx| panel.read(cx).is_dirty()));
    assert!(ui.shows("Desfazer substituição"));
    ui.shot("223-desfazer-substituicao");

    ui.act(UndoReplaceInFiles);
    ui.wait_until("restaurar", |ui| {
        fs::read_to_string(ui.path("Servico.cs")).unwrap().contains("Pedido")
    });
    assert_eq!(
        fs::read_to_string(ui.path("Servico.cs")).unwrap(),
        "class Servico { Pedido Atual; }\r\n"
    );
    assert!(ui.text().starts_with("// Pedido não salvo\n"));
    assert!(!ui.shows("Desfazer substituição"));
}

#[test]
fn file_changed_after_the_preview_is_not_overwritten() {
    let mut ui = Ui::open_orders();
    let query = SearchQuery { text: "Pedido".into(), match_case: true, ..Default::default() };
    ui.preview(query, "Encomenda");
    fs::write(ui.path("Servico.cs"), "class Servico { Pedido Novo; }\n").unwrap();

    ui.click("Aplicar substituição");
    ui.wait_until("o aviso aparecer", |ui| ui.shows("Refazer prévia"));
    ui.shot("224-mudou-depois-da-previa");
    assert_eq!(
        fs::read_to_string(ui.path("Servico.cs")).unwrap(),
        "class Servico { Pedido Novo; }\n"
    );
    assert!(fs::read_to_string(ui.path("Api.cs")).unwrap().contains("Encomenda.Novo"));
}

#[test]
fn undo_leaves_files_changed_again_and_lists_them() {
    let mut ui = Ui::open_orders();
    let query = SearchQuery { text: "Pedido".into(), match_case: true, ..Default::default() };
    ui.preview(query, "Encomenda");
    ui.click("Aplicar substituição");
    ui.wait_until("gravar", |ui| {
        fs::read_to_string(ui.path("Api.cs")).unwrap().contains("Encomenda")
    });
    fs::write(ui.path("Api.cs"), "mexido depois\n").unwrap();

    ui.act(UndoReplaceInFiles);
    ui.wait_until("restaurar", |ui| {
        fs::read_to_string(ui.path("Servico.cs")).unwrap().contains("Pedido")
    });
    assert_eq!(fs::read_to_string(ui.path("Api.cs")).unwrap(), "mexido depois\n");
    assert!(ui.output_like("Mudaram depois da substituição e ficaram como estão: Api.cs"));
}

impl Ui {
    /// Whether the find panel's status says this.
    fn output_like(&mut self, text: &str) -> bool {
        let workspace = self.workspace.clone();
        let find =
            self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).find_panel().clone());
        self.with(|_, cx| find.read(cx).message().is_some_and(|message| message.contains(text)))
    }
}
