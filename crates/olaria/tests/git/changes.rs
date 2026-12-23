//! Staging parts of a file, correcting the last commit and stashes (OLARIA-058).

use std::{fs, process::Command};

use gpui_kit::component::diff::{DiffLineRange, DiffSide};
use olaria::actions::{NextChange, ShowGit};
use olaria_core::editing::line_changes::ChangeKind;

use super::{Ui, git, new_repository};

const CODE: &str = "\
class Pedido
{
    public decimal Frete { get; set; }

    public decimal Subtotal()
    {
        return Itens.Sum(item => item.Preco);
    }

    public decimal Total()
    {
        var desconto = 0m;
        return Subtotal() - desconto;
    }

    public void Fechar()
    {
        Aberto = false;
        Console.WriteLine(\"fechado\");
    }
}
";

/// Three changes: a line was edited, two came and one left.
fn edited() -> String {
    CODE.replace("var desconto = 0m;", "var desconto = Cupom.Valor;")
        .replace(
            "    public decimal Subtotal()",
            "    public Cupom Cupom { get; set; }\n    public bool Aberto { get; set; }\n\n    public decimal Subtotal()",
        )
        .replace("        Console.WriteLine(\"fechado\");\n", "")
}

fn open_order() -> Ui {
    let mut ui = new_repository();
    let home = ui.home.clone();
    fs::write(home.join("Pedido.cs"), CODE).unwrap();
    git(&home, &["add", "."]);
    git(&home, &["commit", "-m", "Pedido"]);
    ui.open_solution(home.join("Loja.csproj"));
    ui.double_click("Pedido.cs");
    ui.act(ShowGit);
    ui
}

impl Ui {
    fn git_output(&self, arguments: &[&str]) -> String {
        let output = Command::new("git").current_dir(&self.home).args(arguments).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    fn marks(&mut self) -> Vec<ChangeKind> {
        self.read_editor(|editor, cx| {
            editor.active().unwrap().read(cx).changes().iter().map(|it| it.kind).collect()
        })
    }

    fn type_everything(&mut self, text: &str) {
        let workspace = self.workspace.clone();
        self.with(|window, cx| {
            let active = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone();
            active.update(cx, |active, cx| active.restore_unsaved(text.to_owned(), window, cx));
        });
        self.settle();
    }

    /// Clicks the strip of the margin next to a line, starting at 0.
    fn click_margin(&mut self, line: usize) {
        use gpui_kit::component::input::{GutterColumn, InputHitArea};
        let workspace = self.workspace.clone();
        let place = self.with(|window, cx| {
            let active = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone();
            let editor = active.read(cx).editor().read(cx);
            let size = window.viewport_size();
            let (width, height) = (f32::from(size.width) as usize, f32::from(size.height) as usize);
            (0..width / 2).step_by(2).find_map(|x| {
                (0..height).step_by(6).find_map(|y| {
                    let at = gpui_kit::point(gpui_kit::px(x as f32), gpui_kit::px(y as f32));
                    let hit = editor.hit_test(at)?;
                    let is_strip = matches!(
                        hit.area,
                        InputHitArea::Gutter { column: Some(GutterColumn::Decorations), .. }
                    );
                    (is_strip && hit.row == Some(line)).then_some(at)
                })
            })
        });
        self.click_at(place.unwrap(), 1);
        self.settle();
    }
}

#[test]
fn changes_show_in_the_margin_and_can_be_staged_or_undone() {
    let mut ui = open_order();
    assert!(ui.marks().is_empty());
    // Before saving.
    ui.type_everything(&edited());
    let all = [ChangeKind::Added, ChangeKind::Modified, ChangeKind::Deleted];
    ui.wait_until("as marcas aparecerem", |ui| ui.marks() == all);
    ui.shot("620-marcas-na-margem");

    ui.press("ctrl-home");
    ui.act(NextChange);
    let line = ui.read_editor(|editor, cx| editor.active().unwrap().read(cx).cursor(cx).0);
    assert_eq!(line, 5);
    ui.act(NextChange);
    let line = ui.read_editor(|editor, cx| editor.active().unwrap().read(cx).cursor(cx).0);
    assert_eq!(line, 15);
    ui.click_margin(14);
    ui.wait_until("abrir a alteração", |ui| ui.shows("Alteração 2 de 3"));
    ui.shot("621-espiada-de-alteracao");
    ui.click("Preparar alteração");
    ui.wait_until("preparar", |ui| ui.marks() == [ChangeKind::Added, ChangeKind::Deleted]);
    let staged = ui.git_output(&["diff", "--cached"]);
    assert!(staged.contains("+        var desconto = Cupom.Valor;"), "{staged}");
    assert!(!staged.contains("Aberto { get") && !staged.contains("-        Console"), "{staged}");
    assert!(!ui.shows("Alteração 2 de 3"));

    // Undoing gives the line back to the text, and Ctrl+Z takes it away again.
    ui.click_margin(20);
    ui.wait_until("abrir a remoção", |ui| ui.shows("Alteração 2 de 2"));
    ui.click("Desfazer alteração");
    ui.wait_until("desfazer", |ui| ui.marks() == [ChangeKind::Added]);
    assert!(ui.text().contains("fechado"));
    ui.press("ctrl-z");
    ui.wait_until("voltar", |ui| ui.marks().len() == 2);
}

#[test]
fn blocks_and_lines_are_staged_from_the_diff() {
    let mut ui = open_order();
    fs::write(ui.home.join("Pedido.cs"), edited()).unwrap();
    ui.refresh_git();
    ui.wait_until("a alteração", |ui| ui.shows("Alteração: Pedido.cs"));
    ui.click("Alteração: Pedido.cs");
    ui.wait_until("os trechos", |ui| ui.shows("Preparar trecho 2"));

    // Two of the three new lines.
    let diff = ui.read_editor(|editor, _| editor.diff().unwrap().clone());
    let range = DiffLineRange::new("Pedido.cs", DiffSide::Modified, 5, 6);
    ui.with(|_, cx| diff.update(cx, |diff, cx| diff.select_lines(range, cx)));
    ui.settle();
    ui.shot("622-preparar-linhas");
    ui.click("Preparar linhas selecionadas");
    ui.wait_until("preparar linhas", |ui| ui.status().staged.len() == 1);
    let staged = ui.git_output(&["diff", "--cached", "--numstat"]);
    assert!(staged.starts_with("2\t0\t"), "{staged}");

    ui.wait_until("sobrar três", |ui| ui.shows("Preparar trecho 3"));
    ui.click("Preparar trecho 2");
    ui.wait_until("preparar o trecho", |ui| !ui.shows("Preparar trecho 3"));
    let staged = ui.git_output(&["diff", "--cached", "--numstat"]);
    assert!(staged.starts_with("3\t1\t"), "{staged}");

    // Undoing asks in place first.
    ui.click("Desfazer trecho 2");
    assert!(ui.shows("Confirmar desfazer trecho"));
    ui.click("Confirmar desfazer trecho");
    ui.wait_until("desfazer o trecho", |ui| !ui.shows("Preparar trecho 2"));
    assert!(fs::read_to_string(ui.home.join("Pedido.cs")).unwrap().contains("fechado"));

    ui.click("Preparada: Pedido.cs");
    ui.wait_until("as preparadas", |ui| ui.shows("Retirar trecho 2"));
    ui.click("Retirar trecho 2");
    ui.wait_until("retirar", |ui| !ui.shows("Retirar trecho 2"));
    let staged = ui.git_output(&["diff", "--cached", "--numstat"]);
    assert!(staged.starts_with("2\t0\t"), "{staged}");
}

#[test]
fn changes_are_put_away_and_come_back() {
    let mut ui = open_order();
    fs::write(ui.home.join("Pedido.cs"), edited()).unwrap();
    ui.refresh_git();
    ui.wait_until("a alteração", |ui| ui.shows("Alteração: Pedido.cs"));
    ui.click("Mensagem do commit");
    ui.type_text("Teste do desconto");
    ui.click("Guardar alterações");
    ui.click("Guardar tudo");
    ui.wait_until("guardar", |ui| ui.shows("Guardado: Teste do desconto"));
    assert_eq!(fs::read_to_string(ui.home.join("Pedido.cs")).unwrap(), CODE);
    assert!(ui.status().changes.is_empty());

    // What is in it, and a second one.
    ui.click("Guardado: Teste do desconto");
    ui.wait_until("exibir", |ui| ui.read_editor(|editor, _| editor.diff().is_some()));
    fs::write(ui.home.join("Program.cs"), "outra\n").unwrap();
    ui.refresh_git();
    ui.wait_until("a outra alteração", |ui| ui.shows("Alteração: Program.cs"));
    ui.click("Guardar alterações");
    ui.click("Guardar tudo");
    ui.wait_until("guardar outra", |ui| ui.shows("Guardados (2)"));
    ui.shot("623-stashes");
    ui.click("Excluir: Pedido");
    ui.click("Confirmar exclusão do guardado");
    ui.wait_until("excluir", |ui| ui.shows("Guardados (1)"));

    ui.click("Aplicar e remover da lista: Teste do desconto");
    ui.wait_until("aplicar", |ui| ui.shows("Alteração: Pedido.cs"));
    assert_eq!(fs::read_to_string(ui.home.join("Pedido.cs")).unwrap(), edited());
    ui.wait_until("sair da lista", |ui| !ui.shows("Guardados (1)"));
}

#[test]
fn the_last_commit_is_corrected_and_sent() {
    let mut ui = open_order();
    let home = ui.home.clone();
    let server = home.join("../servidor.git");
    let server = server.to_str().unwrap();
    git(&home, &["init", "--bare", "--initial-branch=main", server]);
    git(&home, &["remote", "add", "origin", server]);
    git(&home, &["push", "-u", "origin", "main"]);
    ui.refresh_git();
    ui.act(ShowGit);
    ui.click("Corrigir");
    ui.wait_until("a mensagem do último", |ui| {
        ui.read_editor(|editor, cx| editor.git().read(cx).message(cx) == "Pedido")
    });
    let warning = "Este commit já está em origin/main; corrigir exige push forçado.";
    assert!(ui.shows(warning));
    ui.shot("624-corrigir");
    // Changing one's mind leaves the field as it was.
    ui.click("Corrigir");
    assert!(ui.read_editor(|editor, cx| editor.git().read(cx).message(cx).is_empty()));

    fs::write(home.join("Pedido.cs"), edited()).unwrap();
    ui.refresh_git();
    ui.click("Mensagem do commit");
    ui.type_text("Cupom");
    ui.click("Mais formas de confirmar");
    ui.click("Confirmar e enviar");
    ui.wait_until("enviar", |ui| {
        ui.git_output(&["log", "-1", "--format=%s", "origin/main"]) == "Cupom\n"
    });

    fs::write(home.join("Program.cs"), "ajuste\n").unwrap();
    git(&home, &["add", "."]);
    ui.refresh_git();
    ui.click("Corrigir");
    ui.wait_until("a mensagem", |ui| {
        ui.read_editor(|editor, cx| editor.git().read(cx).message(cx) == "Cupom")
    });
    ui.click("Confirmar alterações");
    ui.wait_until("corrigir", |ui| ui.status().staged.is_empty());
    assert_eq!(ui.git_output(&["log", "--format=%s"]), "Cupom\nPedido\nInício do projeto\n");
    assert_eq!(ui.git_output(&["show", "HEAD:Program.cs"]), "ajuste\n");
    assert!(!ui.read_editor(|editor, cx| editor.git().read(cx).is_amending()));
}
