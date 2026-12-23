//! "Repositório Git" (OLARIA-056).

use std::{fs, path::Path};

use olaria::{
    actions::ShowGitRepository,
    views::git_repository::{GitRepositoryPanel, Traffic},
};
use olaria_core::vcs::git::Edge;

use super::{Ui, git, open_repository};

fn commit(folder: &Path, file: &str, text: &str, author: &str, message: &str) {
    let path = folder.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    git(folder, &["add", "."]);
    let author = format!("{author} <{}@example.com>", author.to_lowercase());
    git(folder, &["commit", "--author", &author, "-m", message]);
}

impl Ui {
    fn repository<R>(&mut self, read: impl FnOnce(&GitRepositoryPanel) -> R) -> R {
        self.read_editor(|editor, cx| read(editor.git_repository().unwrap().read(cx)))
    }
}

/// A history with merged branches, a tag, and a server where someone else also works.
fn open_shop() -> Ui {
    let ui = open_repository();
    let home = ui.home.clone();
    commit(&home, "Pedidos/Pedido.cs", "class Pedido;\n", "Ana", "Cria o pedido");
    git(&home, &["tag", "v1.0"]);
    git(&home, &["switch", "-c", "feature/frete"]);
    commit(&home, "Frete/Frete.cs", "class Frete;\n", "Bruno", "Calcula o frete");
    commit(&home, "Frete/Tabela.cs", "class Tabela;\n", "Bruno", "Tabela por região");
    git(&home, &["switch", "main"]);
    commit(&home, "Pedidos/Item.cs", "class Item;\n", "Ana", "Itens do pedido");
    git(&home, &["merge", "--no-ff", "-m", "Junta o frete", "feature/frete"]);
    git(&home, &["switch", "-c", "feature/cupom"]);
    commit(&home, "Cupom.cs", "class Cupom;\n", "Carla", "Aceita cupom de desconto");
    git(&home, &["switch", "main"]);
    let server = home.join("../servidor.git");
    let server = server.to_str().unwrap();
    git(&home, &["init", "--bare", "--initial-branch=main", server]);
    git(&home, &["remote", "add", "origin", server]);
    git(&home, &["push", "-u", "origin", "main"]);
    let other = home.join("../outra");
    git(&home, &["clone", server, other.to_str().unwrap()]);
    git(&other, &["config", "user.name", "Bruno"]);
    git(&other, &["config", "user.email", "bruno@example.com"]);
    commit(&other, "Pedidos/Pedido.cs", "record Pedido;\n", "Bruno", "Pedido vira record");
    git(&other, &["push"]);
    let details = "Total com desconto\n\nSoma os itens e tira o desconto do cupom.";
    fs::write(home.join("Pedidos/Total.cs"), "class Total;\n").unwrap();
    commit(&home, "Pedidos/Pedido.cs", "class Pedido { }\n", "Ana", details);
    ui
}

#[test]
fn browses_the_history_of_a_repository() {
    let mut ui = open_shop();
    ui.refresh_git();
    ui.act(ShowGitRepository);
    ui.wait_until("ler o histórico", |ui| ui.commits().len() == 7);
    let merged = ui.repository(|panel| {
        let at = panel.entries().iter().position(|it| it.commit.subject == "Junta o frete");
        panel.graph_rows()[at.unwrap()].clone()
    });
    let lines = merged.edges.iter().filter(|edge| matches!(edge, Edge::Out { .. })).count();
    assert_eq!(lines, 2);
    assert!(ui.shows("Saída (1)") && !ui.shows("Entrada (1)"));

    // What someone else sent shows up after asking the server.
    ui.click("Repositório: Buscar novidades do servidor");
    ui.wait_until("buscar", |ui| ui.shows("Entrada (1)"));
    assert!(ui.shows("Entrada: Pedido vira record"));
    let incoming = ui.repository(|panel| panel.traffic(Traffic::Incoming).len());
    assert_eq!(incoming, 1);

    // Every branch, then only one of them.
    ui.click("Commits exibidos");
    ui.click("Todas as branches");
    ui.wait_until("todas", |ui| ui.commits().len() == 9);
    ui.shot("600-repositorio-git");
    ui.click("Branch: feature/frete");
    ui.wait_until("uma branch", |ui| {
        let expected =
            ["Tabela por região", "Calcula o frete", "Cria o pedido", "Início do projeto"];
        ui.commits() == expected
    });
    ui.click("Branch: main");
    ui.wait_until("voltar", |ui| ui.commits().len() == 7);
    ui.click("Primeiro pai");
    ui.wait_until("primeiro pai", |ui| ui.commits().len() == 5);
    assert!(ui.repository(|panel| panel.graph_rows().iter().all(|row| row.width() == 1)));
    ui.click("Primeiro pai");
    ui.wait_until("todos os pais", |ui| ui.commits().len() == 7);

    // The details, and one file of the commit.
    ui.click("Commit: Total com desconto");
    ui.wait_until("detalhes", |ui| ui.shows("Assunto: Total com desconto"));
    ui.click("Arquivo do commit: Pedido.cs");
    ui.wait_until("diferença do arquivo", |ui| {
        ui.read_editor(|editor, cx| {
            editor.diff().is_some_and(|diff| diff.read(cx).file_count(cx) == 1)
        })
    });
    ui.act(ShowGitRepository);
    ui.shot("601-detalhes-do-commit");
    let parent = ui.repository(|panel| panel.details().unwrap().parents[0].clone());
    ui.click(&format!("Pai {}", &parent[..7]));
    ui.wait_until("ir para o pai", |ui| ui.shows("Assunto: Junta o frete"));
}

#[test]
fn searches_the_history() {
    let mut ui = open_shop();
    ui.refresh_git();
    ui.act(ShowGitRepository);
    ui.wait_until("ler o histórico", |ui| ui.commits().len() == 7);
    ui.click("Buscar no histórico");
    ui.type_text("bruno");
    ui.wait_until("buscar o autor", |ui| ui.shows("1 de 2"));
    ui.wait_until("detalhes", |ui| ui.shows("Assunto: Tabela por região"));
    ui.press("enter");
    ui.wait_until("próximo", |ui| ui.shows("Assunto: Calcula o frete"));
    assert!(ui.shows("2 de 2"));
    ui.shot("602-busca-no-historico");

    let hash = ui.repository(|panel| panel.entries()[0].commit.hash[..9].to_owned());
    ui.press("ctrl-a");
    ui.type_text(&hash);
    ui.wait_until("buscar o hash", |ui| ui.shows("Assunto: Total com desconto"));
    ui.press("ctrl-a");
    ui.type_text("nada disso");
    ui.wait_until("não achar", |ui| ui.shows("Nenhum commit"));
}

#[test]
fn long_histories_load_as_they_are_read() {
    use std::{
        fmt::Write as _,
        io::Write as _,
        process::{Command, Stdio},
    };

    let mut ui = open_repository();
    let mut stream = String::new();
    for number in 0..10_000 {
        let time = 1_700_000_000 + number;
        let message = format!("Commit {number}");
        writeln!(stream, "commit refs/heads/longa").unwrap();
        writeln!(stream, "committer Ana <ana@example.com> {time} +0000").unwrap();
        writeln!(stream, "data {}\n{message}", message.len()).unwrap();
    }
    let mut import = Command::new("git")
        .current_dir(&ui.home)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    import.stdin.take().unwrap().write_all(stream.as_bytes()).unwrap();
    assert!(import.wait().unwrap().success());
    ui.refresh_git();
    ui.act(ShowGitRepository);
    ui.wait_until("ler as branches", |ui| ui.shows("Branch: longa"));
    ui.click("Branch: longa");
    ui.wait_until("a primeira página", |ui| ui.commits().len() == 500);
    // Something at the very start is found and shown.
    ui.click("Buscar no histórico");
    ui.type_text("commit 42");
    ui.wait_until("achar", |ui| ui.shows("1 de 111"));
    ui.press("shift-enter");
    ui.wait_until("mostrar o último", |ui| ui.shows("Commit: Commit 42"));
    assert!(ui.commits().len() > 9_900);
}

#[test]
fn the_history_fits_any_width() {
    let mut ui = open_shop();
    ui.refresh_git();
    ui.act(ShowGitRepository);
    ui.wait_until("ler o histórico", |ui| ui.commits().len() == 7);
    ui.click("Commit: Total com desconto");
    ui.wait_until("detalhes", |ui| ui.shows("Assunto: Total com desconto"));
    let columns = |ui: &mut Ui| {
        ["Autor", "Data", "ID"].map(|name| ui.shows(&format!("Largura da coluna {name}")))
    };
    assert_eq!(columns(&mut ui), [true; 3]);

    // Medium: the details go below and the buttons lose their names.
    ui.resize(1240., 720.);
    ui.shot("950-git-medio");
    let details = ui.bounds("Assunto: Total com desconto");
    let row = ui.bounds("Commit: Total com desconto");
    assert!(details.top() > row.bottom() && details.left() < row.right());

    // Compact: the branches come in place of the history, and leave when one is chosen.
    ui.resize(900., 720.);
    ui.shot("951-git-estreito");
    ui.resize(760., 720.);
    assert_eq!(columns(&mut ui), [true, true, false]);
    assert!(ui.shows("Commit: Junta o frete") && !ui.shows("Branch: feature/frete"));
    ui.click("Painel de branches");
    ui.shot("952-git-branches");
    assert!(!ui.shows("Commit: Junta o frete"));
    ui.click("Branch: feature/frete");
    ui.wait_until("uma branch", |ui| ui.commits().len() == 4);
    assert!(ui.shows("Commit: Tabela por região"));
}

#[test]
fn the_columns_of_the_history_can_be_dragged() {
    use gpui_kit::{point, px};
    let mut ui = open_shop();
    ui.refresh_git();
    ui.act(ShowGitRepository);
    ui.wait_until("ler o histórico", |ui| ui.commits().len() == 7);
    let divider = "Largura da coluna Autor";
    let before = ui.bounds(divider).center();
    ui.drag_between(before, before - point(px(60.), px(0.)));
    let after = ui.bounds(divider).center();
    assert!((56. ..=60.).contains(&f32::from(before.x - after.x)));
    ui.shot("953-git-coluna");
    // It is still so in the next run.
    let saved = ui.window_layout();
    assert!((186. ..=190.).contains(&saved.sizes["git.author"]));
    ui.double_click(divider);
    assert_eq!(ui.bounds(divider).center().x, before.x);
}
