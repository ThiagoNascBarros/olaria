//! Fixing the history from the list of commits (OLARIA-062).

use std::fs;

use gpui_kit::{
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput,
    test::{TestEventExt as _, TestQueryExt as _},
};
use olaria::actions::ShowGitRepository;
use olaria_core::vcs::git::OperationKind;

use super::{PROGRAM, Ui, branches::commit, git, open_repository};

/// `main` has three commits; `feature/frete` has two of its own, and one of them collides.
fn open_shop() -> Ui {
    let mut ui = open_repository();
    let home = ui.home.clone();
    git(&home, &["switch", "-qc", "feature/frete"]);
    commit(&home, "Frete.cs", "class Frete;\n", "Calcula o frete");
    commit(&home, "Program.cs", &PROGRAM.replace("itens = 3", "itens = 4"), "Quatro itens");
    git(&home, &["switch", "-q", "main"]);
    commit(&home, "Program.cs", &PROGRAM.replace("itens = 3", "itens = 5"), "Cinco itens");
    commit(&home, "Cupom.cs", "class Cupom;\n", "Aceita cupom");
    let server = home.join("../servidor.git");
    let server = server.to_str().unwrap();
    git(&home, &["init", "-q", "--bare", "--initial-branch=main", server]);
    git(&home, &["remote", "add", "origin", server]);
    git(&home, &["push", "-q", "-u", "origin", "main"]);
    ui.refresh_git();
    ui.act(ShowGitRepository);
    ui.click("Commits exibidos");
    ui.click("Todas as branches");
    ui.wait_until("ler o histórico", |ui| ui.commits().len() == 5);
    ui
}

impl Ui {
    /// The commits of the branch in use.
    fn subjects(&self) -> Vec<String> {
        git(&self.home, &["log", "--format=%s"]).lines().map(str::to_owned).collect()
    }

    fn pick(&mut self, row: &str, item: &str) {
        self.right_click(row);
        self.wait_until("abrir o menu", |ui| ui.shows(item));
        self.click(item);
    }

    fn mark(&mut self, row: &str) {
        self.with(|window, cx| {
            let position = window.find_by_label(row).bounds().center();
            let (button, click_count) = (MouseButton::Left, 1);
            let modifiers = Modifiers { control: true, ..Default::default() };
            window.pointer_move(position, None, cx);
            let down =
                MouseDownEvent { button, position, modifiers, click_count, ..Default::default() };
            let up = MouseUpEvent { button, position, modifiers, click_count };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        });
        self.settle();
    }
}

#[test]
fn picks_and_reverts_commits() {
    let mut ui = open_shop();
    ui.right_click("Commit: Calcula o frete");
    ui.wait_until("abrir o menu", |ui| ui.shows("Copiar ID do commit"));
    ui.shot("660-menu-do-commit");
    ui.press("escape");
    ui.pick("Commit: Calcula o frete", "Cherry-pick");
    ui.wait_until("aplicar", |ui| ui.subjects()[0] == "Calcula o frete");
    assert!(ui.home.join("Frete.cs").exists());

    ui.pick("Commit: Aceita cupom", "Reverter");
    ui.wait_until("reverter", |ui| ui.subjects()[0] == "Revert \"Aceita cupom\"");
    assert!(!ui.home.join("Cupom.cs").exists());

    // A collision goes to the Git panel, as a merge does.
    ui.pick("Commit: Quatro itens", "Cherry-pick");
    ui.wait_until("parar no conflito", |ui| ui.shows("Cherry-pick com conflitos (1 arquivo)"));
    let operation = ui.status().operation.unwrap();
    assert_eq!(operation.kind, OperationKind::CherryPick);
}

#[test]
fn a_reset_asks_first_and_can_be_undone() {
    let mut ui = open_shop();
    let before = ui.subjects();
    ui.pick("Commit: Cinco itens", "Redefinir e manter alterações (--mixed)");
    ui.wait_until("redefinir", |ui| ui.subjects()[0] == "Cinco itens");
    assert!(ui.home.join("Cupom.cs").exists());
    ui.click("Desfazer redefinição");
    ui.wait_until("desfazer", |ui| ui.subjects() == before);
    ui.wait_until("sumir", |ui| !ui.shows("Desfazer redefinição"));

    ui.pick("Commit: Início do projeto", "Redefinir e excluir alterações (--hard)");
    let hash = git(&ui.home, &["rev-list", "--max-parents=0", "HEAD"])[..7].to_owned();
    let question =
        format!("As alterações não confirmadas e os commits depois de {hash} serão perdidos.");
    assert!(ui.shows(&question));
    ui.click("Cancelar redefinição");
    assert!(!ui.shows(&question));
    assert_eq!(ui.subjects(), before);
    ui.pick("Commit: Início do projeto", "Redefinir e excluir alterações (--hard)");
    ui.shot("661-confirmar-reset");
    ui.click("Redefinir");
    ui.wait_until("redefinir", |ui| ui.subjects() == ["Início do projeto"]);
    ui.wait_until("reler o arquivo", |ui| ui.text() == PROGRAM);
    assert!(ui.shows(&format!("main voltou para {hash}.")));
    ui.shot("664-desfazer-redefinicao");
    ui.click("Desfazer redefinição");
    ui.wait_until("desfazer", |ui| ui.subjects() == before);
    assert!(ui.home.join("Cupom.cs").exists());
}

#[test]
fn compares_commits_branches_and_the_disk() {
    let mut ui = open_shop();
    ui.click("Commit: Aceita cupom");
    ui.mark("Commit: Início do projeto");
    ui.pick("Commit: Aceita cupom", "Comparar commits");
    ui.wait_until("comparar", |ui| ui.shows("Arquivo comparado: Cupom.cs"));
    assert!(ui.shows("Arquivo comparado: Program.cs"));
    ui.shot("662-comparar-commits");
    ui.click("Arquivo comparado: Program.cs");
    ui.wait_until("mostrar a diferença", |ui| {
        ui.read_editor(|editor, cx| {
            editor.diff().is_some_and(|diff| diff.read(cx).file_count(cx) == 1)
        })
    });

    ui.act(ShowGitRepository);
    ui.pick("Branch: feature/frete", "Comparar com “main”");
    let summary = "O que feature/frete traz para main: 2 arquivos. 2 commits só em \
                   feature/frete, 2 commits só em main.";
    ui.wait_until("comparar as branches", |ui| ui.shows(summary));
    assert!(ui.shows("Arquivo comparado: Frete.cs") && !ui.shows("Arquivo comparado: Cupom.cs"));
    ui.shot("665-comparar-branches");

    ui.act(ShowGitRepository);
    // A plain click leaves only this one chosen.
    ui.click("Commit: Aceita cupom");
    ui.pick("Commit: Aceita cupom", "Comparar com local");
    ui.wait_until("comparar com o disco", |ui| !ui.shows("Arquivo comparado: Frete.cs"));
    fs::write(ui.home.join("Novo.cs"), "class Novo;\n").unwrap();
    ui.refresh_git();
    ui.wait_until("notar o arquivo novo", |ui| ui.shows("Arquivo comparado: Novo.cs"));
}

#[test]
fn picks_the_chosen_commits_from_the_oldest() {
    let mut ui = open_shop();
    git(&ui.home.clone(), &["switch", "-qc", "limpa", "main~2"]);
    ui.refresh_git();
    ui.click("Commit: Aceita cupom");
    ui.mark("Commit: Cinco itens");
    ui.pick("Commit: Cinco itens", "Cherry-pick de 2 commits");
    let expected = ["Aceita cupom", "Cinco itens", "Início do projeto"];
    ui.wait_until("aplicar", |ui| ui.subjects() == expected);
}

#[test]
fn tags_are_created_sent_and_deleted() {
    let mut ui = open_shop();
    ui.pick("Commit: Aceita cupom", "Nova marca...");
    ui.fill("new-tag-name", "v 1");
    assert!(ui.shows("O nome não pode ter espaços."));
    ui.fill("new-tag-name", "v0.8.0");
    ui.fill("new-tag-message", "Versão com frete e cupom");
    ui.shot("663-nova-tag");
    ui.click("Criar marca");
    ui.wait_until("criar", |ui| ui.shows("Marca: v0.8.0"));
    assert_eq!(git(&ui.home, &["cat-file", "-t", "v0.8.0"]).trim(), "tag");

    let on_server = |ui: &Ui| git(&ui.home, &["ls-remote", "--tags", "--refs", "origin"]);
    ui.pick("Marca: v0.8.0", "Enviar para origin");
    ui.wait_until("enviar", |ui| on_server(ui).contains("v0.8.0"));
    ui.pick("Marca: v0.8.0", "Excluir de origin");
    assert!(ui.shows("Excluir a marca v0.8.0 de origin, para todos?"));
    ui.click("Confirmar exclusão da marca");
    ui.wait_until("excluir do servidor", |ui| on_server(ui).is_empty());

    ui.pick("Marca: v0.8.0", "Fazer checkout");
    let detached = "Você está fora de uma branch: os commits novos não ficam em nenhuma.";
    ui.wait_until("sair da branch", |ui| ui.shows(detached));
    ui.pick("Marca: v0.8.0", "Excluir local");
    ui.click("Confirmar exclusão da marca");
    ui.wait_until("excluir", |ui| !ui.shows("Marca: v0.8.0"));
}
