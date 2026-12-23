//! The merge editor (OLARIA-060).

use std::{fs, process::Command};

use gpui_kit::{Entity, component::input::EditorState};
use olaria::{
    actions::{NextConflict, ShowGit},
    views::editor::MergePanel,
};

use super::{Ui, git, new_repository};

const CART: &str = "namespace Loja;\n\npublic class Carrinho\n{\n    public decimal Frete()\n    {\n        var frete = 10;\n        return frete;\n    }\n\n    public decimal Total(decimal itens)\n    {\n        return itens + Frete();\n    }\n\n    public bool Vazio() => false;\n}\n";

/// `outra` and `main` changed the same two lines, and `outra` also changed a third one.
fn open_conflicted() -> Ui {
    let mut ui = new_repository();
    let home = ui.home.clone();
    let write = |text: String, message: &str| {
        fs::write(home.join("Carrinho.cs"), text).unwrap();
        git(&home, &["add", "-A"]);
        git(&home, &["commit", "-q", "-m", message]);
    };
    write(CART.to_owned(), "Cria o carrinho");
    git(&home, &["switch", "-q", "-c", "outra"]);
    let theirs = CART
        .replace("frete = 10;", "frete = 20;")
        .replace("itens + Frete()", "itens + Frete() - Desconto")
        .replace("=> false", "=> Itens.Count == 0");
    write(theirs, "Frete de 20 e desconto");
    git(&home, &["switch", "-q", "main"]);
    let ours = CART
        .replace("frete = 10;", "frete = Tabela.Frete;\n        Registrar(frete);")
        .replace("itens + Frete()", "Math.Round(itens + Frete(), 2)");
    write(ours, "Frete da tabela");
    let merge = Command::new("git").current_dir(&home).args(["merge", "outra"]).output().unwrap();
    assert!(!merge.status.success());
    ui.open_solution(home.join("Loja.csproj"));
    ui.act(ShowGit);
    ui.refresh_git();
    ui
}

impl Ui {
    fn merge<R>(&mut self, read: impl FnOnce(&MergePanel) -> R) -> R {
        self.read_editor(|editor, cx| read(editor.merges().next().unwrap().read(cx)))
    }

    fn open_merge(&mut self) {
        self.click("Conflito: Carrinho.cs");
        self.wait_until("abrir a mesclagem", |ui| {
            ui.read_editor(|editor, _| editor.merges().next().is_some())
        });
    }

    fn pending(&mut self) -> usize {
        self.merge(|panel| panel.merge().unwrap().pending())
    }

    fn merge_editor(&mut self, index: usize) -> Entity<EditorState> {
        self.merge(|panel| panel.editors().unwrap()[index].clone())
    }

    fn result(&mut self) -> String {
        let editor = self.merge_editor(2);
        self.with(|_, cx| editor.read(cx).value().to_string())
    }

    fn cart(&self) -> String {
        fs::read_to_string(self.home.join("Carrinho.cs")).unwrap()
    }

    fn close_active_tab(&mut self) {
        self.click("Fechar Carrinho.cs (Mesclando), com alterações não salvas");
    }
}

#[test]
fn conflicts_are_solved_by_picking_sides_and_typing() {
    let mut ui = open_conflicted();
    ui.open_merge();
    // What only one side changed is already there.
    assert_eq!(ui.pending(), 2);
    assert!(ui.shows("2 conflitos restantes"));
    assert!(ui.result().contains("=> Itens.Count == 0"));
    assert!(ui.result().contains("frete = 10;"));
    ui.wait_until("desenhar", |ui| ui.shows("Entrada no conflito 1"));
    ui.shot("640-editor-de-mesclagem");

    // Both sides, in the order of the clicks.
    ui.click("Entrada no conflito 1");
    ui.click("Atual no conflito 1");
    let both = "        var frete = 20;\n        var frete = Tabela.Frete;\n        Registrar(frete);\n        return";
    assert!(ui.result().contains(both));
    assert!(ui.shows("1 conflito restante"));
    ui.shot("641-combinar");
    // Undoing takes the pick back.
    let result = ui.merge_editor(2);
    ui.with(|window, cx| result.update(cx, |editor, cx| editor.focus(window, cx)));
    ui.press("ctrl-z");
    assert!(!ui.result().contains("Registrar"));
    ui.press("ctrl-z");
    assert_eq!(ui.pending(), 2);
    ui.click("Atual no conflito 1");

    // Typing over the second one solves it.
    ui.act(NextConflict);
    ui.with(|window, cx| result.update(cx, |editor, cx| editor.focus(window, cx)));
    ui.press("shift-end");
    ui.type_text("        return Math.Round(itens + Frete() - Desconto, 2);");
    assert_eq!(ui.pending(), 0);
    assert!(ui.shows("Nenhum conflito restante"));
    let expected = CART
        .replace("frete = 10;", "frete = Tabela.Frete;\n        Registrar(frete);")
        .replace("itens + Frete()", "Math.Round(itens + Frete() - Desconto, 2)")
        .replace("=> false", "=> Itens.Count == 0");
    assert_eq!(ui.result(), expected);

    ui.click("Aceitar Mesclagem");
    ui.wait_until("resolver", |ui| ui.status().conflicts.is_empty());
    assert_eq!(ui.cart(), expected);
    assert!(ui.read_editor(|editor, _| editor.merges().next().is_none()));
    ui.wait_until("oferecer o fim", |ui| ui.shows("Mesclagem em andamento"));
    ui.shot("642-concluir-mesclagem");
    ui.click("Concluir mesclagem");
    ui.wait_until("concluir", |ui| ui.status().operation.is_none());
}

#[test]
fn a_merge_can_be_left_halfway() {
    let mut ui = open_conflicted();
    ui.open_merge();
    ui.click("Atual no conflito 1");
    // Closing would lose it.
    ui.close_active_tab();
    assert!(ui.shows("O que foi resolvido aqui ainda não foi aceito e será perdido."));
    ui.click("Voltar");
    ui.click("Aceitar Mesclagem");
    ui.click("Salvar assim mesmo");
    ui.wait_until("salvar", |ui| ui.read_editor(|editor, _| editor.merges().next().is_none()));
    assert_eq!(ui.status().conflicts.len(), 1);
    assert!(ui.cart().contains("Tabela.Frete") && ui.cart().contains("<<<<<<<"));

    // From the file with the markers, it goes on from there.
    ui.act(olaria::actions::ExplorerSearch);
    ui.double_click("Carrinho.cs");
    ui.click("Abrir editor de mesclagem");
    ui.wait_until("abrir", |ui| ui.read_editor(|editor, _| editor.merges().next().is_some()));
    assert_eq!(ui.pending(), 1);
    ui.act(NextConflict);
    ui.settle();
    ui.click("Conflito 2 resolvido");
    assert_eq!(ui.pending(), 0);
    ui.click("Aceitar Entrada");
    assert!(ui.result().contains("frete = 20;") && ui.result().contains("- Desconto"));
    ui.close_active_tab();
    ui.shot("644-fechar-sem-aceitar");
    ui.click("Fechar sem aceitar");
    assert!(ui.read_editor(|editor, _| editor.merges().next().is_none()));
    assert_eq!(ui.status().conflicts.len(), 1);
}

#[test]
fn the_three_editors_scroll_together() {
    let mut ui = open_conflicted();
    ui.open_merge();
    // Lines written before the second conflict are more rows in the three.
    let editors = [0, 1, 2].map(|index| ui.merge_editor(index));
    ui.with(|window, cx| editors[2].update(cx, |editor, cx| editor.focus(window, cx)));
    ui.press("ctrl-home");
    for _ in 0..30 {
        ui.press("enter");
    }
    ui.click("Atual no conflito 1");
    ui.act(NextConflict);
    ui.settle();
    let mut places = || {
        let found = ui.with(|_, cx| {
            editors.each_ref().map(|editor| {
                let editor = editor.read(cx);
                // It has another number in each one.
                let text = editor.value().to_string();
                let row = text.lines().position(|line| line.contains("decimal Total")).unwrap();
                let top = editor.row_bounds(row).unwrap().top();
                (editor.scroll_offset().y, top)
            })
        });
        ui.settle();
        found
    };
    let before = places();
    assert!(before[0].0 < gpui_kit::px(-100.));
    assert_eq!([before[1].0, before[2].0], [before[0].0; 2]);
    assert_eq!(before[0].1, before[1].1);
    // As with the wheel, over any of them.
    let up = before[0].0 + gpui_kit::px(20.);
    ui.with(|_, cx| {
        editors[1].update(cx, |editor, cx| {
            editor.set_scroll_offset(gpui_kit::point(gpui_kit::px(0.), up), cx);
        });
    });
    ui.settle();
    ui.settle();
    let offsets = ui.with(|_, cx| editors.each_ref().map(|it| it.read(cx).scroll_offset().y));
    assert_eq!(offsets, [up; 3]);
}

#[test]
fn a_file_deleted_by_one_side_is_kept_or_deleted() {
    for keep in [true, false] {
        let mut ui = new_repository();
        let home = ui.home.clone();
        let commit = |message: &str| {
            git(&home, &["add", "-A"]);
            git(&home, &["commit", "-q", "-m", message]);
        };
        fs::write(home.join("Cupom.cs"), "class Cupom;\n").unwrap();
        commit("Cria o cupom");
        git(&home, &["switch", "-q", "-c", "outra"]);
        fs::remove_file(home.join("Cupom.cs")).unwrap();
        commit("Exclui o cupom");
        git(&home, &["switch", "-q", "main"]);
        fs::write(home.join("Cupom.cs"), "class Cupom { }\n").unwrap();
        commit("Muda o cupom");
        Command::new("git").current_dir(&home).args(["merge", "outra"]).output().unwrap();
        ui.open_solution(home.join("Loja.csproj"));
        ui.act(ShowGit);
        ui.refresh_git();
        ui.click("Conflito: Cupom.cs");
        ui.wait_until("perguntar", |ui| ui.shows("Manter arquivo"));
        if keep {
            ui.shot("643-excluido-por-um-lado");
        }
        ui.click(if keep { "Manter arquivo" } else { "Excluir arquivo" });
        ui.wait_until("resolver", |ui| ui.status().conflicts.is_empty());
        assert_eq!(home.join("Cupom.cs").exists(), keep);
    }
}
