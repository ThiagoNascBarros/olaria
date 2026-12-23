//! Git through the window, with real repositories.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

#[path = "git/branches.rs"]
mod branches;
#[path = "git/changes.rs"]
mod changes;
mod common;
#[path = "git/file_history.rs"]
mod file_history;
#[path = "git/network.rs"]
mod network;
#[path = "git/repository.rs"]
mod repository;

use std::{fs, path::Path, process::Command};

use common::Ui;
use gpui_kit::test::TestWindowExt as _;
use olaria::actions::{ShowGit, ShowGitRepository};
use olaria_core::vcs::git::{ChangeKind, Status};

const PROGRAM: &str = "var total = 0;\nvar itens = 3;\nConsole.WriteLine(total);\n";

fn git(folder: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git").current_dir(folder).args(arguments).output().unwrap();
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Solution with one commit, opened with `Program.cs` in a tab.
fn open_repository() -> Ui {
    let mut ui = new_repository();
    ui.open_solution(ui.home.join("Loja.csproj"));
    ui.double_click("Program.cs");
    ui.act(ShowGit);
    ui
}

/// The solution of [`open_repository`], still closed.
fn new_repository() -> Ui {
    let ui = Ui::new();
    let home = ui.home.clone();
    fs::write(home.join("Loja.csproj"), "<Project/>").unwrap();
    fs::write(home.join("Program.cs"), PROGRAM).unwrap();
    git(&home, &["init", "--initial-branch=main"]);
    for (name, value) in
        [("user.name", "Ana"), ("user.email", "ana@example.com"), ("commit.gpgsign", "false")]
    {
        git(&home, &["config", name, value]);
    }
    git(&home, &["add", "."]);
    git(&home, &["commit", "-m", "Início do projeto"]);
    ui
}

impl Ui {
    fn focus_document(&mut self) {
        let workspace = self.workspace.clone();
        self.with(|window, cx| {
            let active = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone();
            active.update(cx, |active, cx| active.focus(window, cx));
        });
        self.settle();
    }

    fn status(&mut self) -> Status {
        self.read_editor(|editor, cx| editor.git().read(cx).status().unwrap().clone())
    }

    fn text(&mut self) -> String {
        self.read_editor(|editor, cx| editor.active().unwrap().read(cx).text(cx).to_string())
    }

    fn commits(&mut self) -> Vec<String> {
        self.read_editor(|editor, cx| {
            let commits = editor.git_repository().unwrap().read(cx).entries();
            commits.iter().map(|entry| entry.commit.subject.clone()).collect()
        })
    }

    /// As when the window becomes active again.
    fn refresh_git(&mut self) {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.update(cx, |workspace, cx| workspace.refresh(cx)));
        self.settle();
    }
}

#[test]
fn reviews_stages_commits_and_discards() {
    let mut ui = open_repository();
    assert!(ui.status().changes.is_empty());

    ui.focus_document();
    ui.press("ctrl-home");
    ui.with(|window, cx| window.input("// olá\n", cx));
    ui.press("ctrl-s");
    ui.wait_until("a alteração aparecer", |ui| ui.shows("Alteração: Program.cs"));
    ui.click("Alteração: Program.cs");
    let files = ui.read_editor(|editor, cx| editor.diff().map(|diff| diff.read(cx).file_count(cx)));
    assert_eq!(files, Some(1));
    ui.shot("60-git");

    ui.act(ShowGitRepository);
    ui.click("Preparar Program.cs");
    ui.wait_until("preparar", |ui| ui.status().staged.len() == 1);
    ui.click("Mensagem do commit");
    ui.type_text("Cumprimenta");
    ui.press("ctrl-enter");
    ui.wait_until("confirmar", |ui| ui.commits() == ["Cumprimenta", "Início do projeto"]);
    assert!(ui.status().staged.is_empty());
    ui.click("Commit: Cumprimenta");
    ui.shot("61-historico");

    // A file changed by another program shows up and can be discarded, including in its tab.
    fs::write(ui.home.join("Program.cs"), "quebrado\n").unwrap();
    ui.wait_until("notar a mudança de fora", |ui| {
        ui.refresh_git();
        ui.shows("Alteração: Program.cs")
    });
    ui.click("Descartar Program.cs");
    ui.click("Descartar");
    ui.wait_until("descartar", |ui| ui.status().changes.is_empty());
    assert_eq!(ui.text(), format!("// olá\n{PROGRAM}"));
}

#[test]
fn switching_branches_updates_the_open_file() {
    let mut ui = open_repository();
    git(&ui.home.clone(), &["switch", "-c", "feature/x"]);
    fs::write(ui.home.join("Program.cs"), "outra\n").unwrap();
    git(&ui.home.clone(), &["commit", "-am", "Outra"]);
    git(&ui.home.clone(), &["switch", "main"]);
    ui.refresh_git();

    ui.click("Trocar de branch");
    ui.shot("62-branches");
    ui.wait_until("ler as branches", |ui| ui.shows("Ir para feature/x"));
    ui.click("Ir para feature/x");
    ui.wait_until("trocar de branch", |ui| {
        ui.status().branch.as_deref() == Some("feature/x") && ui.text() == "outra\n"
    });
}

#[test]
fn conflicts_are_resolved_side_by_side() {
    let mut ui = open_repository();
    let home = ui.home.clone();
    let file = home.join("Program.cs");
    git(&home, &["switch", "-c", "deles"]);
    fs::write(&file, PROGRAM.replace("itens = 3", "itens = 4")).unwrap();
    git(&home, &["commit", "-am", "Quatro"]);
    git(&home, &["switch", "main"]);
    fs::write(&file, PROGRAM.replace("itens = 3", "itens = 5")).unwrap();
    git(&home, &["commit", "-am", "Cinco"]);
    let merge = Command::new("git").current_dir(&home).args(["merge", "deles"]).output().unwrap();
    assert!(!merge.status.success());
    ui.refresh_git();
    assert_eq!(ui.status().conflicts[0].kind, ChangeKind::Conflicted);

    ui.click("Conflito: Program.cs");
    ui.shot("63-conflito");
    ui.click("Aceitar a que chega");
    ui.click("Salvar resolução");
    ui.wait_until("resolver", |ui| ui.status().conflicts.is_empty());
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(text, PROGRAM.replace("itens = 3", "itens = 4"));
    assert_eq!(ui.status().staged.len(), 1);
}

#[test]
fn folder_without_git_can_become_a_repository() {
    let mut ui = Ui::new();
    fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
    ui.open_solution(ui.home.join("Loja.csproj"));
    ui.act(ShowGit);
    ui.click("Criar repositório");
    ui.wait_until("criar", |ui| {
        ui.read_editor(|editor, cx| editor.git().read(cx).status().is_some())
    });
}
