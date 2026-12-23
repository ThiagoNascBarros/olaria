//! Creating, switching, joining and deleting branches (OLARIA-057).

use std::{fs, path::Path};

use olaria::actions::{ExplorerSearch, ShowGit, ShowGitRepository};
use olaria_core::vcs::git::OperationKind;

use super::{PROGRAM, Ui, git, open_repository};

pub fn commit(home: &Path, file: &str, text: &str, message: &str) {
    fs::write(home.join(file), text).unwrap();
    git(home, &["add", "."]);
    git(home, &["commit", "-qm", message]);
}

/// `main` and `feature/x` changed the same line; `feature/x` also has a new file.
fn open_diverged() -> Ui {
    let mut ui = open_repository();
    let home = ui.home.clone();
    git(&home, &["branch", "feature/frete"]);
    git(&home, &["switch", "-qc", "feature/x"]);
    commit(&home, "Program.cs", &PROGRAM.replace("itens = 3", "itens = 4"), "Quatro itens");
    commit(&home, "Cupom.cs", "class Cupom;\n", "Cupom de desconto");
    git(&home, &["switch", "-q", "main"]);
    commit(&home, "Program.cs", &PROGRAM.replace("itens = 3", "itens = 5"), "Cinco itens");
    ui.refresh_git();
    ui.settle();
    ui
}

impl Ui {
    fn is_on(&mut self, branch: &str) -> bool {
        self.status().branch.as_deref() == Some(branch)
    }

    fn open_branches(&mut self, row: &str) {
        self.refresh_git();
        self.act(ShowGitRepository);
        self.wait_until("ler as branches", |ui| ui.shows(row));
    }

    /// Picks an item of the menu of a branch.
    fn pick_in_menu(&mut self, row: &str, item: &str) {
        self.right_click(row);
        self.wait_until("abrir o menu", |ui| ui.shows(item));
        self.click(item);
    }
}

#[test]
fn creates_a_branch_from_the_list() {
    let mut ui = open_diverged();
    ui.click("Trocar de branch");
    ui.wait_until("ler as branches", |ui| ui.shows("Ir para feature/x"));
    ui.shot("610-lista-de-branches");

    ui.click("Nova branch");
    ui.fill("new-branch-name", "nova..branch");
    assert!(ui.shows("“..” não pode aparecer no nome."));
    ui.press("enter");
    assert!(ui.is_on("main"));
    ui.fill("new-branch-name", "feature/x");
    assert!(ui.shows("Já existe uma branch chamada feature/x."));
    ui.press("escape");
    assert!(!ui.shows("Criar branch"));

    ui.click("Trocar de branch");
    ui.click("Nova branch");
    ui.fill("new-branch-name", "feature/nova");
    ui.press("enter");
    ui.wait_until("criar", |ui| ui.is_on("feature/nova"));
    // The status bar has the same list.
    ui.click("Branch atual");
    ui.wait_until("ler as branches", |ui| ui.shows("Ir para main"));
    ui.fill("picker-search", "mai");
    assert!(!ui.shows("Ir para feature/x"));
    ui.press("enter");
    ui.wait_until("voltar", |ui| ui.is_on("main"));
}

#[test]
fn creates_renames_and_deletes_in_the_tree() {
    let mut ui = open_diverged();
    ui.open_branches("Branch: feature/x");
    ui.pick_in_menu("Branch: feature/x", "Nova branch a partir de “feature/x”...");
    ui.fill("new-branch-name", "feature/cupom");
    ui.shot("611-nova-branch-inline");
    // Another window took the focus for the picture.
    ui.fill("new-branch-name", "feature/cupom");
    ui.press("enter");
    ui.wait_until("criar", |ui| ui.is_on("feature/cupom"));
    assert!(ui.home.join("Cupom.cs").exists());

    ui.wait_until("mostrar a nova", |ui| ui.shows("Branch: feature/cupom"));
    ui.pick_in_menu("Branch: feature/cupom", "Renomear");
    ui.fill("branch-name", "feature/desconto");
    ui.press("enter");
    ui.wait_until("renomear", |ui| ui.is_on("feature/desconto"));

    // Going back to `main` closes the tab of a file that only exists there.
    ui.act(ExplorerSearch);
    ui.wait_until("mostrar o arquivo", |ui| ui.shows("Cupom.cs"));
    ui.double_click("Cupom.cs");
    ui.open_branches("Branch: main");
    ui.pick_in_menu("Branch: main", "Fazer checkout");
    ui.wait_until("trocar", |ui| ui.is_on("main"));
    assert!(ui.read_editor(|editor, cx| {
        editor.documents().all(|it| !it.read(cx).document().path().ends_with("Cupom.cs"))
    }));

    // `feature/desconto` has the same commits as `feature/x`; that one is not in `main`.
    ui.wait_until("reler", |ui| ui.shows("Branch: feature/desconto"));
    ui.pick_in_menu("Branch: feature/x", "Excluir");
    assert!(ui.shows("Excluir feature/x?"));
    ui.click("Confirmar exclusão da branch");
    ui.wait_until("avisar", |ui| {
        ui.shows("feature/x tem commits que não estão em nenhuma outra branch.")
    });
    ui.shot("614-excluir-branch");
    ui.click("Confirmar exclusão da branch");
    ui.wait_until("excluir", |ui| !ui.shows("Branch: feature/x"));
}

#[test]
fn changes_in_the_way_are_never_lost_without_asking() {
    let mut ui = open_diverged();
    let file = ui.home.join("Program.cs");
    let changed = PROGRAM.replace("itens = 3", "itens = 9");
    fs::write(&file, &changed).unwrap();
    ui.open_branches("Branch: feature/x");
    // The current commit already goes along; the other one collides.
    ui.pick_in_menu("Branch: feature/x", "Fazer checkout");
    let blocked = "Program.cs seria sobrescrito ao ir para feature/x.";
    ui.wait_until("avisar", |ui| ui.shows(blocked));
    assert!(ui.is_on("main"));
    ui.shot("612-trocar-com-alteracoes");

    ui.click("Descartar e trocar");
    assert!(ui.shows("Todas as alterações não confirmadas serão perdidas."));
    ui.click("Cancelar");
    assert!(ui.shows(blocked));
    ui.click("Guardar e trocar");
    ui.wait_until("trocar", |ui| ui.is_on("feature/x"));
    assert!(!ui.shows(blocked));
    let stashes = git(&ui.home, &["stash", "list"]);
    assert_eq!(stashes.lines().count(), 1);
    assert_eq!(fs::read_to_string(&file).unwrap(), PROGRAM.replace("itens = 3", "itens = 4"));

    fs::write(&file, &changed).unwrap();
    ui.refresh_git();
    ui.pick_in_menu("Branch: main", "Fazer checkout");
    ui.wait_until("avisar", |ui| ui.shows("Program.cs seria sobrescrito ao ir para main."));
    ui.click("Descartar e trocar");
    ui.click("Descartar tudo e trocar");
    ui.wait_until("trocar", |ui| ui.is_on("main"));
    assert!(ui.status().changes.is_empty());
}

#[test]
fn merges_with_and_without_conflicts() {
    let mut ui = open_diverged();
    ui.open_branches("Branch: feature/x");
    ui.pick_in_menu("Branch: feature/x", "Mesclar “feature/x” em “main”");
    ui.wait_until("parar nos conflitos", |ui| ui.status().conflicts.len() == 1);
    ui.act(ShowGit);
    ui.wait_until("avisar", |ui| ui.shows("Mesclagem com conflitos (1 arquivo)"));
    ui.shot("613-mesclagem-com-conflitos");

    ui.click("Abortar");
    ui.click("Confirmar abortar");
    ui.wait_until("abortar", |ui| ui.status().operation.is_none());
    assert!(ui.status().conflicts.is_empty());
    assert_eq!(ui.read_editor(|editor, cx| editor.git().read(cx).message(cx)), "");

    ui.pick_in_menu("Branch: feature/x", "Mesclar “feature/x” em “main”");
    ui.wait_until("parar de novo", |ui| ui.status().conflicts.len() == 1);
    fs::write(ui.home.join("Program.cs"), PROGRAM.replace("itens = 3", "itens = 6")).unwrap();
    git(&ui.home, &["add", "Program.cs"]);
    ui.refresh_git();
    ui.wait_until("oferecer o fim", |ui| ui.shows("Mesclagem em andamento"));
    ui.click("Concluir mesclagem");
    ui.wait_until("concluir", |ui| ui.status().operation.is_none());
    let last = git(&ui.home, &["log", "-1", "--format=%s %p"]);
    assert!(last.starts_with("Merge branch 'feature/x'"));
    assert_eq!(last.split_whitespace().count(), 5);
}

#[test]
fn rebases_step_by_step() {
    let mut ui = open_diverged();
    git(&ui.home, &["switch", "-q", "feature/x"]);
    ui.open_branches("Branch: main");
    ui.pick_in_menu("Branch: main", "Rebasear “feature/x” em “main”");
    ui.act(ShowGit);
    ui.wait_until("parar no conflito", |ui| {
        ui.shows("Rebase de feature/x: passo 1 de 2, com conflitos (1 arquivo)")
    });
    let operation = ui.status().operation.unwrap();
    assert_eq!(operation.kind, OperationKind::Rebase { step: 1, total: 2 });
    fs::write(ui.home.join("Program.cs"), PROGRAM.replace("itens = 3", "itens = 8")).unwrap();
    git(&ui.home, &["add", "Program.cs"]);
    ui.refresh_git();
    ui.click("Continuar");
    ui.wait_until("concluir", |ui| ui.status().operation.is_none() && ui.is_on("feature/x"));
    let log = git(&ui.home, &["log", "--format=%s"]);
    let expected = ["Cupom de desconto", "Quatro itens", "Cinco itens", "Início do projeto"];
    assert_eq!(log.lines().collect::<Vec<_>>(), expected);
}

#[test]
fn remote_branches_are_checked_out_followed_and_deleted() {
    let mut ui = open_diverged();
    let home = ui.home.clone();
    let server = home.join("../servidor.git");
    git(&home, &["init", "-q", "--bare", server.to_str().unwrap()]);
    git(&home, &["remote", "add", "origin", server.to_str().unwrap()]);
    git(&home, &["push", "-q", "origin", "main", "feature/x"]);
    git(&home, &["branch", "-D", "feature/x"]);
    ui.open_branches("Remota: origin/feature/x");
    ui.pick_in_menu("Remota: origin/feature/x", "Fazer checkout");
    ui.wait_until("criar a local", |ui| {
        ui.is_on("feature/x") && ui.status().upstream.as_deref() == Some("origin/feature/x")
    });
    ui.wait_until("reler", |ui| ui.shows("Branch: feature/x"));
    ui.pick_in_menu("Branch: feature/x", "Deixar de acompanhar “origin/feature/x”");
    ui.wait_until("deixar", |ui| ui.status().upstream.is_none());

    ui.pick_in_menu("Remota: origin/feature/x", "Excluir de origin");
    ui.click("Confirmar exclusão da branch");
    ui.wait_until("excluir", |ui| !ui.shows("Remota: origin/feature/x"));
    assert!(!git(&home, &["ls-remote", "origin"]).contains("feature/x"));
}

#[test]
fn unsaved_text_survives_the_switch() {
    let mut ui = open_repository();
    let home = ui.home.clone();
    git(&home, &["switch", "-qc", "feature/frete"]);
    commit(&home, "Program.cs", &PROGRAM.replace("itens = 3", "itens = 4"), "Quatro itens");
    git(&home, &["switch", "-q", "main"]);
    ui.refresh_git();
    ui.focus_document();
    ui.press("ctrl-home");
    ui.type_text("// rascunho");
    ui.press("enter");
    let text = ui.text();
    ui.open_branches("Branch: feature/frete");
    ui.pick_in_menu("Branch: feature/frete", "Fazer checkout");
    // It is saved first, and then collides with the other branch.
    ui.wait_until("avisar", |ui| {
        ui.shows("Program.cs seria sobrescrito ao ir para feature/frete.")
    });
    assert_eq!(fs::read_to_string(ui.home.join("Program.cs")).unwrap(), text);
    ui.click("Guardar e trocar");
    ui.wait_until("trocar", |ui| ui.is_on("feature/frete"));
    assert!(git(&ui.home, &["stash", "show", "-p"]).contains("// rascunho"));
}
