//! Cloning, remotes, passwords and synchronizing (OLARIA-061), with servers in this process.

use std::{
    fs,
    io::{BufRead as _, BufReader, Write as _},
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
};

use olaria::actions::{CloneRepository, GitFetch, GitPush, ShowGit, ShowGitSettings};
use olaria_core::vcs::git::{Progress, Question, Remote};

use super::{Ui, git, new_repository};

/// `ana:segredo` in Base64.
const LOGIN: &str = "Authorization: Basic YW5hOnNlZ3JlZG8=";

/// A bare copy of the repository, which can also be read as plain files.
fn server_of(home: &Path) -> tempfile::TempDir {
    let server = tempfile::tempdir().unwrap();
    git(home, &["clone", "-q", "--bare", ".", server.path().to_str().unwrap()]);
    git(server.path(), &["update-server-info"]);
    server
}

/// Serves the files of a repository over HTTP to who has the password.
fn serve(folder: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://127.0.0.1:{}/loja.git", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let folder = folder.clone();
            std::thread::spawn(move || answer(stream, &folder));
        }
    });
    address
}

fn answer(mut stream: TcpStream, folder: &Path) {
    let lines: Vec<_> = BufReader::new(stream.try_clone().unwrap())
        .lines()
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty())
        .collect();
    let path = lines.first().and_then(|line| line.split(' ').nth(1)).unwrap_or_default();
    let file = path.split('?').next().unwrap().trim_start_matches("/loja.git/");
    let (status, body) = match fs::read(folder.join(file)) {
        _ if !lines.iter().any(|line| line == LOGIN) => {
            ("401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"loja\"", Vec::new())
        }
        Ok(body) => ("200 OK", body),
        Err(_) => ("404 Not Found", Vec::new()),
    };
    let head =
        format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    stream.write_all(head.as_bytes()).ok();
    stream.write_all(&body).ok();
}

impl Ui {
    fn use_askpass(&mut self) {
        let workspace = self.workspace.clone();
        let program = env!("CARGO_BIN_EXE_olaria").into();
        self.with(|_, cx| workspace.update(cx, |workspace, _| workspace.set_askpass(program)));
    }

    fn question(&mut self) -> Option<Question> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).connection().read(cx).question().cloned())
    }

    fn is_connected(&mut self) -> bool {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).connection().read(cx).is_active())
    }

    fn solution_name(&mut self) -> Option<String> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            workspace.read(cx).editor().map(|editor| editor.read(cx).solution().name.clone())
        })
    }

    fn remotes(&mut self) -> Vec<Remote> {
        self.read_editor(|editor, cx| editor.git_settings().unwrap().read(cx).remotes().to_vec())
    }

    fn open_with_git(&mut self) {
        self.open_solution(self.home.join("Loja.csproj"));
        self.act(ShowGit);
        self.wait_until("ler o repositório", |ui| {
            ui.read_editor(|editor, cx| editor.git().read(cx).status().is_some())
        });
    }
}

#[test]
fn clones_from_the_start_screen_with_a_password() {
    let mut ui = new_repository();
    ui.use_askpass();
    fs::write(ui.home.join("Loja.slnx"), "<Solution/>").unwrap();
    git(&ui.home.clone(), &["add", "."]);
    git(&ui.home.clone(), &["commit", "-m", "Solução"]);
    let server = server_of(&ui.home);
    let address = serve(server.path().to_path_buf());

    ui.click("Clonar um repositório");
    ui.click("Clonar");
    assert!(ui.shows("Informe o endereço do repositório."));
    ui.fill("clone-address", &address);
    ui.shot("650-clonar-na-tela-inicial");
    ui.click("Clonar");
    ui.wait_until("pedir a senha", |ui| ui.question().is_some());
    assert!(matches!(ui.question(), Some(Question::Username { .. })));
    ui.fill("git-username", "ana");
    ui.fill("git-secret", "errada");
    ui.click("Continuar");
    ui.wait_until("recusar", |ui| ui.shows("O servidor não aceitou o usuário ou a senha."));
    assert!(!ui.home.join("source/repos/loja").exists());

    ui.click("Clonar");
    ui.wait_until("pedir de novo", |ui| ui.question().is_some());
    ui.fill("git-username", "ana");
    ui.fill("git-secret", "segredo");
    ui.press("enter");
    ui.wait_until("abrir a solução", |ui| ui.solution_name().as_deref() == Some("Loja"));
    assert!(ui.home.join("source/repos/loja/Loja.slnx").exists());
    assert!(!ui.is_connected());
}

#[test]
fn a_clone_can_be_cancelled_and_offers_every_solution() {
    let mut ui = new_repository();
    // Accepts and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("git://127.0.0.1:{}/loja", silent.local_addr().unwrap().port());
    ui.act(CloneRepository);
    ui.fill("clone-address", &address);
    ui.click("Clonar");
    let _connection = silent.accept().unwrap();
    assert!(ui.is_connected());
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let view = workspace.read(cx).connection().clone();
        let progress = Progress {
            stage: "Recebendo objetos",
            percent: Some(45),
            detail: "12,40 MiB | 3,10 MiB/s".into(),
        };
        view.update(cx, |view, cx| view.set_progress(progress, cx));
    });
    ui.settle();
    assert!(ui.shows("Recebendo objetos: 45%"));
    ui.shot("651-clonando");
    ui.click("Cancelar operação do Git");
    ui.wait_until("cancelar", |ui| !ui.is_connected());
    assert!(!ui.home.join("source/repos/loja").exists());

    let home = ui.home.clone();
    fs::create_dir(home.join("web")).unwrap();
    fs::write(home.join("Loja.slnx"), "<Solution/>").unwrap();
    fs::write(home.join("web/Web.slnx"), "<Solution/>").unwrap();
    git(&home, &["add", "."]);
    git(&home, &["commit", "-m", "Soluções"]);
    let server = server_of(&home);
    ui.fill("clone-address", server.path().to_str().unwrap());
    ui.click("Clonar");
    ui.wait_until("oferecer as soluções", |ui| ui.shows("Abrir web/Web.slnx"));
    ui.click("Abrir web/Web.slnx");
    ui.wait_until("abrir a escolhida", |ui| ui.solution_name().as_deref() == Some("Web"));
}

#[test]
fn a_remembered_password_is_not_asked_again() {
    let mut ui = new_repository();
    ui.use_askpass();
    let home = ui.home.clone();
    let server = server_of(&home);
    let address = serve(server.path().to_path_buf());
    let kept = server.path().join("senhas");
    git(&home, &["remote", "add", "origin", &address]);
    git(&home, &["config", "credential.helper", &format!("store --file={}", kept.display())]);
    ui.open_with_git();

    ui.act(GitFetch);
    ui.wait_until("pedir a senha", |ui| ui.question().is_some());
    ui.fill("git-username", "ana");
    ui.fill("git-secret", "segredo");
    ui.shot("652-credencial-inline");
    // Used once and not kept.
    ui.click("Lembrar");
    ui.click("Continuar");
    ui.wait_until("buscar", |ui| !ui.is_connected());
    git(&home, &["rev-parse", "--verify", "origin/main"]);
    ui.wait_until("esquecer a senha", |_| {
        fs::read_to_string(&kept).unwrap_or_default().trim().is_empty()
    });

    ui.act(GitFetch);
    ui.wait_until("pedir outra vez", |ui| ui.question().is_some());
    ui.fill("git-username", "ana");
    ui.fill("git-secret", "segredo");
    ui.click("Lembrar");
    ui.click("Continuar");
    ui.wait_until("buscar de novo", |ui| !ui.is_connected());
    assert!(fs::read_to_string(&kept).unwrap().contains("ana:segredo"));
    ui.act(GitFetch);
    ui.wait_until("buscar sem perguntar", |ui| {
        assert_eq!(ui.question(), None);
        !ui.is_connected()
    });
}

#[test]
fn ssh_asks_about_the_server_and_the_key() {
    let mut ui = new_repository();
    ui.use_askpass();
    let home = ui.home.clone();
    let server = server_of(&home);
    let ssh = server.path().join("ssh-falso");
    // Asks like OpenSSH, then runs here the command that would run there.
    let script = r#"#!/bin/sh
trust=$("$SSH_ASKPASS" "The authenticity of host 'servidor (10.0.0.1)' can't be established.
ED25519 key fingerprint is SHA256:abc.
Are you sure you want to continue connecting (yes/no/[fingerprint])? ") || exit 255
[ "$trust" = yes ] || exit 255
[ "$("$SSH_ASKPASS" "Enter passphrase for key '/home/ana/.ssh/id_ed25519': ")" = frase ] || {
  echo "git@servidor: Permission denied (publickey)." >&2; exit 255; }
for command; do :; done
eval "$command"
"#;
    fs::write(&ssh, script).unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    git(&home, &["config", "core.sshCommand", ssh.to_str().unwrap()]);
    git(&home, &["config", "ssh.variant", "simple"]);
    git(&home, &["remote", "add", "origin", &format!("git@servidor:{}", server.path().display())]);
    ui.open_with_git();

    ui.act(GitFetch);
    ui.wait_until("mostrar a impressão digital", |ui| {
        matches!(ui.question(), Some(Question::Trust { .. }))
    });
    assert!(ui.shows("Primeira conexão com servidor"));
    ui.click("Confiar");
    ui.wait_until("pedir a frase", |ui| matches!(ui.question(), Some(Question::Passphrase { .. })));
    ui.fill("git-secret", "frase");
    ui.click("Continuar");
    ui.wait_until("buscar", |ui| !ui.is_connected());
    git(&home, &["rev-parse", "--verify", "origin/main"]);

    // Refusing to answer stops everything.
    ui.act(GitFetch);
    ui.wait_until("perguntar de novo", |ui| ui.question().is_some());
    ui.click("Não responder ao servidor");
    ui.wait_until("parar", |ui| !ui.is_connected());
}

#[test]
fn remotes_are_edited_in_their_rows_and_a_refused_push_is_explained() {
    let mut ui = new_repository();
    let home = ui.home.clone();
    let server = server_of(&home);
    let other = tempfile::tempdir().unwrap();
    git(other.path(), &["clone", "-q", server.path().to_str().unwrap(), "."]);
    for (name, value) in
        [("user.name", "Bia"), ("user.email", "bia@example.com"), ("commit.gpgsign", "false")]
    {
        git(other.path(), &["config", name, value]);
    }
    fs::write(other.path().join("Bia.cs"), "// Bia\n").unwrap();
    git(other.path(), &["add", "."]);
    git(other.path(), &["commit", "-m", "Da Bia"]);
    git(other.path(), &["push", "-q"]);
    ui.open_with_git();

    ui.act(ShowGitSettings);
    ui.click("Adicionar remoto");
    ui.fill("remote-fetch", "ext::sh");
    ui.click("Salvar remoto");
    assert!(ui.remotes().is_empty());
    ui.fill("remote-fetch", server.path().to_str().unwrap());
    ui.press("enter");
    ui.wait_until("adicionar", |ui| ui.remotes().len() == 1);
    ui.click("Adicionar remoto");
    ui.fill("remote-name", "copia");
    ui.fill("remote-fetch", "https://github.com/ana/loja.git");
    ui.fill("remote-push", "git@github.com:ana/loja.git");
    ui.click("Salvar remoto");
    ui.wait_until("adicionar o segundo", |ui| ui.remotes().len() == 2);
    ui.click("Editar o remoto copia");
    ui.shot("653-remotos");
    ui.fill("remote-name", "espelho");
    ui.press("enter");
    ui.wait_until("renomear", |ui| ui.remotes().iter().any(|it| it.name == "espelho"));
    ui.click("Remover o remoto espelho");
    ui.click("Confirmar remoção de espelho");
    ui.wait_until("remover", |ui| ui.remotes().len() == 1);

    git(&home, &["commit", "--allow-empty", "-m", "Da Ana"]);
    ui.click("Rebase da branch local ao puxar");
    ui.act(GitPush);
    ui.wait_until("recusar o envio", |ui| ui.shows("O remoto tem commits que você não tem."));
    ui.shot("654-envio-recusado");
    git(&home, &["fetch", "-q"]);
    git(&home, &["branch", "--set-upstream-to=origin/main"]);
    ui.refresh_git();
    ui.click("Puxar e enviar de novo");
    ui.wait_until("sincronizar", |ui| {
        !ui.is_connected() && !ui.shows("O remoto tem commits que você não tem.")
    });
    let log = std::process::Command::new("git")
        .current_dir(server.path())
        .args(["log", "--format=%s", "main"])
        .output()
        .unwrap();
    // On top of what was there, without a merge.
    assert_eq!(String::from_utf8(log.stdout).unwrap(), "Da Ana\nDa Bia\nInício do projeto\n");
}

#[test]
fn a_new_repository_can_have_a_gitignore() {
    let mut ui = Ui::new();
    let home = ui.home.clone();
    fs::write(home.join("Loja.csproj"), "<Project/>").unwrap();
    ui.open_solution(home.join("Loja.csproj"));
    ui.act(ShowGit);
    ui.click("Modelo de .gitignore");
    assert!(ui.shows("Nenhum"));
    ui.press("escape");
    ui.shot("655-criar-repositorio");
    ui.click("Criar repositório");
    ui.wait_until("criar", |ui| {
        ui.read_editor(|editor, cx| editor.git().read(cx).status().is_some())
    });
}
