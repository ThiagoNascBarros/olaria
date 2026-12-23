//! Blame and the history of files and lines (OLARIA-059).

use std::{fs, path::Path};

use olaria::{
    actions::{
        CompareWithUnmodified, ExplorerSearch, ShowFileHistory, ShowGitSettings,
        ShowSelectionHistory, ToggleBlame,
    },
    views::editor::DocumentPanel,
};

use super::{Ui, git, new_repository};

const ORDER: &str = "namespace Loja;\n\npublic class Pedido\n{\n    private readonly List<Item> itens = [];\n\n    public decimal Somar()\n    {\n        return itens.Sum(item => item.Preco);\n    }\n\n    public decimal Frete()\n    {\n        return 10;\n    }\n}\n";

fn commit(home: &Path, author: &str, date: &str, message: &str) {
    git(home, &["add", "-A"]);
    let author = format!("{author} <{}@example.com>", author.to_lowercase());
    git(home, &["commit", "-q", "--author", &author, "--date", date, "-m", message]);
}

/// `Pedido.cs` was `Compra.cs`, and three people changed it.
fn open_order() -> Ui {
    let mut ui = new_repository();
    let home = ui.home.clone();
    let summing = ORDER.replace("itens.Sum(item => item.Preco)", "0");
    fs::write(home.join("Compra.cs"), summing.replace("Pedido", "Compra")).unwrap();
    commit(&home, "Ana", "2026-03-02T12:00:00Z", "Cria a compra");
    git(&home, &["mv", "Compra.cs", "Pedido.cs"]);
    fs::write(home.join("Pedido.cs"), summing).unwrap();
    commit(&home, "Bruno", "2026-07-10T12:00:00Z", "Compra vira pedido");
    fs::write(home.join("Pedido.cs"), ORDER).unwrap();
    let message = "Soma os itens do pedido\n\nAntes o total era sempre zero.";
    commit(&home, "Carla", "2026-11-20T12:00:00Z", message);
    fs::write(home.join("Outro.cs"), "class Outro;\n").unwrap();
    commit(&home, "Ana", "2026-12-01T12:00:00Z", "Outra classe");
    ui.open_solution(home.join("Loja.csproj"));
    ui.double_click("Pedido.cs");
    ui.refresh_git();
    ui
}

impl Ui {
    fn document<R>(&mut self, read: impl FnOnce(&DocumentPanel) -> R) -> R {
        self.read_editor(|editor, cx| read(editor.active().unwrap().read(cx)))
    }

    fn blamed(&mut self) -> Vec<Option<String>> {
        self.document(|panel| {
            let blame = panel.blame().unwrap();
            let subject = |line| blame.commit_at(line).map(|it| it.subject.clone());
            (0..blame.line_count() as u32).map(subject).collect()
        })
    }
}

#[test]
fn the_column_says_who_changed_each_line() {
    let mut ui = open_order();
    ui.act(ToggleBlame);
    ui.wait_until("ler o blame", |ui| ui.document(|panel| panel.blame().is_some()));
    let blamed = ui.blamed();
    assert_eq!(blamed[0].as_deref(), Some("Cria a compra"));
    assert_eq!(blamed[2].as_deref(), Some("Compra vira pedido"));
    assert_eq!(blamed[8].as_deref(), Some("Soma os itens do pedido"));
    ui.wait_until("desenhar", |ui| ui.shows("Blame da linha 9: Carla, Soma os itens do pedido"));

    // What is being typed is in no commit, and the lines below keep theirs.
    ui.focus_document();
    ui.press("ctrl-home");
    ui.type_text("// Vendas");
    ui.press("enter");
    ui.wait_until("reler", |ui| {
        ui.shows("Blame da linha 1: não confirmado")
            && ui.shows("Blame da linha 10: Carla, Soma os itens do pedido")
    });
    ui.shot("630-blame-coluna");

    // The version before the commit opens only for reading, with its own blame.
    ui.right_click("Blame da linha 10: Carla, Soma os itens do pedido");
    ui.click("Anotar a revisão anterior");
    ui.wait_until("abrir a versão anterior", |ui| ui.document(|panel| panel.revision().is_some()));
    assert!(ui.text().contains("return 0;"));
    ui.wait_until("ler o blame anterior", |ui| ui.document(|panel| panel.blame().is_some()));
    assert_eq!(ui.blamed()[8].as_deref(), Some("Cria a compra"));
    ui.wait_until("desenhar", |ui| ui.shows("Blame da linha 3: Bruno, Compra vira pedido"));
    ui.shot("634-revisao-anterior");
    ui.click("Blame da linha 3: Bruno, Compra vira pedido");
    ui.wait_until("mostrar o commit", |ui| ui.shows("Assunto: Compra vira pedido"));
}

#[test]
fn the_line_in_use_says_who_changed_it() {
    let mut ui = open_order();
    ui.act(ShowGitSettings);
    ui.click("Mostrar blame na linha atual");
    ui.click("Pedido.cs");
    ui.focus_document();
    ui.press("ctrl-home");
    for _ in 0..8 {
        ui.press("down");
    }
    ui.wait_until("mostrar o blame", |ui| {
        let text = ui.document(|panel| panel.inline_blame());
        text.is_some_and(|text| {
            text.starts_with("Carla, há") && text.ends_with("• Soma os itens do pedido")
        })
    });
    ui.shot("631-blame-embutido");
    ui.type_text(" ");
    assert_eq!(ui.document(|panel| panel.inline_blame()), None);
}

#[test]
fn the_history_of_a_file_goes_past_its_old_name() {
    let mut ui = open_order();
    ui.act(ShowFileHistory);
    let expected = ["Soma os itens do pedido", "Compra vira pedido", "Cria a compra"];
    ui.wait_until("filtrar", |ui| ui.commits() == expected);
    assert!(ui.shows("Histórico de Pedido.cs"));
    ui.click("Commit: Compra vira pedido");
    ui.wait_until("ler o commit", |ui| ui.shows("Assunto: Compra vira pedido"));
    ui.shot("632-historico-do-arquivo");
    ui.click("Comparar com Anterior");
    ui.wait_until("comparar", |ui| {
        ui.read_editor(|editor, cx| {
            editor.diff().is_some_and(|diff| diff.read(cx).file_count(cx) == 1)
        })
    });

    ui.act(ShowFileHistory);
    ui.click("Mostrar todo o repositório");
    ui.wait_until("voltar", |ui| ui.commits().len() == 5);

    // From the tree.
    ui.act(ExplorerSearch);
    ui.right_click("Outro.cs");
    ui.click("Exibir histórico");
    ui.wait_until("filtrar", |ui| ui.commits() == ["Outra classe"]);
}

#[test]
fn the_history_of_a_selection_has_only_what_changed_it() {
    let mut ui = open_order();
    ui.focus_document();
    ui.press("ctrl-home");
    ui.type_text("// ainda não está no Git");
    ui.press("enter");
    // Lines that are in no commit have no history to show.
    ui.press("up");
    ui.act(ShowSelectionHistory);
    ui.settle();
    assert!(ui.read_editor(|editor, _| editor.git_repository().is_none()));
    for _ in 0..9 {
        ui.press("down");
    }
    ui.press("shift-down");
    ui.act(ShowSelectionHistory);
    ui.wait_until("filtrar", |ui| ui.commits() == ["Soma os itens do pedido", "Cria a compra"]);
    assert!(ui.shows("Histórico da linha 9 de Pedido.cs"));
    ui.shot("633-historico-da-selecao");
}

#[test]
fn compares_what_is_being_edited_with_the_last_commit() {
    let mut ui = open_order();
    ui.focus_document();
    ui.press("ctrl-home");
    ui.type_text("// Vendas");
    ui.press("enter");
    ui.act(CompareWithUnmodified);
    ui.wait_until("comparar", |ui| {
        ui.read_editor(|editor, cx| {
            editor.diff().is_some_and(|diff| diff.read(cx).file_count(cx) == 1)
        })
    });
    ui.shot("635-nao-modificado");
}
