//! Pull requests of GitHub (OLARIA-063), with a site in this process and a keyring in a folder.

use std::{
    fs,
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use olaria::{
    actions::{GitPush, ShowAccounts, ShowGit, ShowPullRequests},
    views::pull_requests::PullsPanel,
};
use olaria_core::{
    hosting::github::{LinePlace, Side, Site},
    support::keyring::SecretTool,
};
use serde_json::{Value, json};

use super::{PROGRAM, Ui, branches::commit, git, open_repository};

const LINE: &str = "Comentário na linha";

/// What is on the site, as the API shows it.
#[derive(Default)]
struct Shop {
    pulls: Vec<Value>,
    comments: Vec<Value>,
    lines: Vec<Value>,
    /// What was typed in the browser.
    is_authorized: bool,
}

struct Hosted {
    ui: Ui,
    shop: Arc<Mutex<Shop>>,
    site: Site,
    keyring: PathBuf,
}

fn pull(number: u64, title: &str, author: &str, head: &str) -> Value {
    json!({
        "number": number, "title": title, "user": { "login": author },
        "assignees": [{ "login": "bia" }], "draft": number == 14, "state": "open",
        "merged_at": null, "updated_at": format!("2026-12-23T10:{number}:00Z"),
        "html_url": format!("http://localhost/ana/loja/pull/{number}"),
        "body": "Soma o **frete** no total.\n\n- por peso\n- por região",
        "head": { "ref": head, "sha": "abc", "repo": { "full_name": "ana/loja" } },
        "base": { "ref": "main", "sha": "def", "repo": { "full_name": "ana/loja" } },
    })
}

fn comment(id: u64, author: &str, text: &str) -> Value {
    json!({
        "id": id, "user": { "login": author }, "body": text, "path": "Program.cs",
        "line": 2, "side": "RIGHT", "created_at": "2026-12-23T11:00:00Z",
    })
}

impl Shop {
    fn answer(&mut self, request: &str, token: bool, sent: &Value) -> (u16, Value) {
        let ok = |value: Value| (200, value);
        match request {
            "POST /login/device/code" => {
                return ok(json!({
                    "device_code": "aparelho", "user_code": "WDJB-MJHT", "interval": 1,
                    "verification_uri": "http://localhost/login/device", "expires_in": 900,
                }));
            }
            "POST /login/oauth/access_token" if self.is_authorized => {
                return ok(json!({ "access_token": "segredo" }));
            }
            "POST /login/oauth/access_token" => {
                return ok(json!({ "error": "authorization_pending" }));
            }
            _ if !token => return (401, json!({ "message": "Bad credentials" })),
            _ => {}
        }
        let (method, address) = request.split_once(' ').unwrap();
        let (path, query) = address.split_once('?').unwrap_or((address, ""));
        let path = path.strip_prefix("/repos/ana/loja").unwrap_or(path);
        let head = query.split('&').find_map(|it| it.strip_prefix("head=ana:"));
        let head = head.map(|it| it.replace("%2F", "/"));
        match (method, path) {
            ("GET", "/user") => ok(json!({ "login": "ana" })),
            ("GET", "") => ok(json!({ "default_branch": "main" })),
            ("GET", "/pulls") => {
                let of_head =
                    |it: &&Value| head.as_ref().is_none_or(|head| it["head"]["ref"] == **head);
                ok(self.pulls.iter().filter(of_head).cloned().collect())
            }
            ("POST", "/pulls") => {
                let text = |name: &str| sent[name].as_str().unwrap().to_owned();
                let mut new = pull(15, &text("title"), "ana", &text("head"));
                (new["body"], new["draft"]) = (sent["body"].clone(), sent["draft"].clone());
                self.pulls.push(new.clone());
                (201, new)
            }
            ("GET", path) if path.ends_with("/files") => ok(json!([
                {
                    "filename": "Program.cs", "status": "modified", "additions": 1, "deletions": 1,
                    "patch": "@@ -1,3 +1,3 @@\n var total = 0;\n-var itens = 3;\n+var itens = 4;\n \
                              Console.WriteLine(total);",
                },
                { "filename": "logo.png", "status": "added", "additions": 0, "deletions": 0 },
            ])),
            ("GET", path) if path.ends_with("/reviews") => ok(json!([{
                "user": { "login": "bia" }, "body": "Quase lá.", "state": "CHANGES_REQUESTED",
                "submitted_at": "2026-12-23T11:05:00Z",
            }])),
            ("GET", path) if path.starts_with("/issues") => ok(self.comments.clone().into()),
            ("GET", path) if path.ends_with("/comments") => ok(self.lines.clone().into()),
            ("GET", path) => {
                let number: u64 = path.strip_prefix("/pulls/").unwrap().parse().unwrap();
                let found = self.pulls.iter().find(|it| it["number"] == number);
                found.cloned().map_or((404, Value::Null), ok)
            }
            ("POST", path) => {
                let id = 100 + (self.comments.len() + self.lines.len()) as u64;
                let mut new = comment(id, "ana", sent["body"].as_str().unwrap());
                if path.starts_with("/issues") {
                    self.comments.push(new);
                    return (201, json!({}));
                }
                let answered = path.strip_suffix("/replies").and_then(|it| it.rsplit('/').next());
                match answered {
                    Some(id) => new["in_reply_to_id"] = id.parse::<u64>().unwrap().into(),
                    None => {
                        assert_eq!(sent["commit_id"], "abc");
                        (new["line"], new["side"]) = (sent["line"].clone(), sent["side"].clone());
                    }
                }
                self.lines.push(new);
                (201, json!({}))
            }
            _ => (404, Value::Null),
        }
    }
}

fn answer(mut stream: TcpStream, shop: &Mutex<Shop>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let head: Vec<_> = reader
        .by_ref()
        .lines()
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty())
        .map(|line| line.replace("authorization:", "Authorization:"))
        .collect();
    let Some(first) = head.first() else { return };
    let size = head.iter().find_map(|line| {
        let (name, value) = line.split_once(": ")?;
        name.eq_ignore_ascii_case("content-length").then(|| value.parse::<usize>().unwrap())
    });
    let mut sent = vec![0; size.unwrap_or(0)];
    reader.read_exact(&mut sent).unwrap();
    let request = first.rsplit_once(' ').unwrap().0;
    let token = head.iter().any(|line| line == "Authorization: Bearer segredo");
    let sent = serde_json::from_slice(&sent).unwrap_or_default();
    let (code, body) = shop.lock().unwrap().answer(request, token, &sent);
    let body = body.to_string();
    let size = body.len();
    let head = format!("HTTP/1.1 {code} X\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n");
    stream.write_all((head + &body).as_bytes()).ok();
}

/// A `secret-tool` that keeps its only secret in a file next to it.
fn fake_keyring(folder: &std::path::Path) -> PathBuf {
    let program = folder.join("secret-tool");
    let script = "#!/bin/sh\nf=\"$0.secret\"\ncase $1 in\nstore) cat > \"$f\";;\n\
                  clear) rm -f \"$f\";;\n\
                  *) [ -f \"$f\" ] || exit 1; printf 'secret = %s\\nattribute.username = ana\\n' \
                  \"$(cat \"$f\")\";;\nesac\n";
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    program
}

/// `feature/frete`, with a commit that was not sent, in a repository that is on the site.
fn open_hosted() -> Hosted {
    let mut ui = open_repository();
    let home = ui.home.clone();
    let shop = Arc::new(Mutex::new(Shop::default()));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let web = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let serving = shop.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            answer(stream, &serving);
        }
    });
    let server = home.join("../servidor.git");
    let server = server.to_str().unwrap();
    git(&home, &["init", "-q", "--bare", "--initial-branch=main", server]);
    git(&home, &["config", &format!("url.{server}.insteadOf"), &format!("{web}/ana/loja.git")]);
    git(&home, &["remote", "add", "origin", &format!("{web}/ana/loja.git")]);
    git(&home, &["push", "-q", "-u", "origin", "main"]);
    git(&home, &["switch", "-qc", "feature/frete"]);
    commit(&home, "Program.cs", &PROGRAM.replace("itens = 3", "itens = 4"), "Calcula o frete");
    let keyring = fake_keyring(home.parent().unwrap());
    let site = Site {
        api: web.clone(),
        web,
        client_id: Some("olaria".into()),
        keyring: SecretTool::new(&keyring),
    };
    ui.use_site(&site);
    ui.refresh_git();
    Hosted { ui, shop, site, keyring: keyring.with_extension("secret") }
}

impl Ui {
    fn use_site(&mut self, site: &Site) {
        let (workspace, site) = (self.workspace.clone(), site.clone());
        self.with(|_, cx| workspace.update(cx, |it, cx| it.set_github(site, cx)));
    }

    fn pulls<R>(&mut self, read: impl FnOnce(&PullsPanel) -> R) -> R {
        self.read_editor(|editor, cx| read(editor.pulls().unwrap().read(cx)))
    }

    fn enter_with_token(&mut self) {
        self.act(ShowPullRequests);
        self.wait_until("pedir o token", |ui| ui.shows("Entrar no GitHub"));
        self.click("Token do GitHub");
        self.type_text("segredo");
        self.click("Entrar no GitHub");
        self.wait_until("entrar", |ui| ui.pulls(|it| it.account().is_some()));
    }

    fn conversations(&mut self) -> Vec<(usize, Vec<String>)> {
        self.pulls(|it| {
            let threads = it.details().unwrap().threads.iter();
            let read = threads.map(|thread| {
                let line = thread.place.as_ref().map_or(0, |it| it.line);
                (line, thread.comments.iter().map(|it| it.body.clone()).collect())
            });
            read.collect()
        })
    }
}

#[test]
fn enters_with_a_code_and_leaves() {
    let Hosted { mut ui, shop, site, keyring } = open_hosted();
    ui.act(ShowAccounts);
    ui.wait_until("oferecer o navegador", |ui| ui.shows("Entrar pelo navegador"));
    ui.click("Entrar pelo navegador");
    ui.wait_until("mostrar o código", |ui| ui.shows("Código: WDJB-MJHT"));
    ui.shot("670-entrar-no-github");
    shop.lock().unwrap().is_authorized = true;
    ui.wait_until("entrar", |ui| ui.shows("Você entrou como ana."));
    ui.wait_until("guardar o token", |_| keyring.exists());
    assert_eq!(fs::read_to_string(&keyring).unwrap(), "segredo");

    // Another day, the keyring says who entered.
    ui.open_solution(ui.home.join("Loja.csproj"));
    ui.use_site(&site);
    ui.refresh_git();
    ui.act(ShowAccounts);
    ui.wait_until("lembrar da conta", |ui| ui.shows("Você entrou como ana."));
    ui.click("Sair do GitHub");
    ui.wait_until("apagar o token", |_| !keyring.exists());
    assert!(ui.shows("Entrar no GitHub"));
}

#[test]
fn refuses_a_wrong_token() {
    let mut ui = open_hosted().ui;
    ui.act(ShowPullRequests);
    ui.wait_until("pedir o token", |ui| ui.shows("Entrar no GitHub"));
    ui.click("Token do GitHub");
    ui.type_text("errado");
    ui.click("Entrar no GitHub");
    ui.wait_until("recusar", |ui| ui.shows("O GitHub não aceitou este token."));
}

#[test]
fn creates_a_pull_request_from_the_branch_that_was_sent() {
    let Hosted { mut ui, shop, .. } = open_hosted();
    ui.enter_with_token();
    ui.act(ShowGit);
    ui.act(GitPush);
    ui.wait_until("oferecer a pull request", |ui| ui.shows("Criar uma pull request"));
    ui.click("Criar uma pull request");
    ui.wait_until("ler a branch", |ui| ui.shows("Branch de destino: main"));
    ui.click("Descrição");
    ui.type_text("Soma o **frete** no total.");
    ui.click("Rascunho");
    ui.shot("671-criar-pr");
    ui.click("Prévia");
    ui.click("Criar a pull request");
    ui.wait_until("abrir a pull request", |ui| ui.shows("#15 Calcula o frete"));
    let created = shop.lock().unwrap().pulls[0].clone();
    assert_eq!(created["title"], "Calcula o frete");
    assert_eq!(created["body"], "Soma o **frete** no total.");
    assert_eq!(created["head"]["ref"], "feature/frete");
    assert_eq!(created["draft"], true);

    // One is enough: with it there, neither the panel nor the page offers another.
    commit(&ui.home.clone(), "Cupom.cs", "class Cupom;\n", "Aceita cupom");
    ui.refresh_git();
    ui.act(ShowGit);
    ui.act(GitPush);
    ui.wait_until("enviar", |ui| ui.status().ahead == 0);
    assert!(!ui.shows("Criar uma pull request"));
    ui.act(ShowPullRequests);
    ui.wait_until("listar", |ui| ui.shows("Pull request 15: Calcula o frete"));
    ui.click("Criar pull request");
    ui.wait_until("achar a que existe", |ui| {
        ui.shows("Esta branch já tem a pull request #15: Calcula o frete")
    });
}

#[test]
fn says_that_the_branch_was_not_sent() {
    let mut ui = open_hosted().ui;
    ui.enter_with_token();
    ui.click("Criar pull request");
    ui.wait_until("avisar", |ui| ui.shows("Esta branch ainda não foi enviada ao GitHub."));
    ui.click("Enviar a branch");
    ui.wait_until("enviar", |ui| !ui.shows("Esta branch ainda não foi enviada ao GitHub."));
}

#[test]
fn reviews_a_pull_request_line_by_line() {
    let Hosted { mut ui, shop, .. } = open_hosted();
    let home = ui.home.clone();
    git(&home, &["push", "-q", "origin", "feature/frete"]);
    git(&home, &["switch", "-q", "main"]);
    git(&home, &["branch", "-qD", "feature/frete"]);
    git(&home, &["update-ref", "-d", "refs/remotes/origin/feature/frete"]);
    {
        let mut shop = shop.lock().unwrap();
        shop.pulls = vec![
            pull(14, "Aceita cupom de desconto", "bia", "feature/cupom"),
            pull(12, "Calcula o frete", "ana", "feature/frete"),
        ];
        shop.lines = vec![comment(1, "bia", "Por que quatro?")];
    }
    ui.refresh_git();
    ui.enter_with_token();
    ui.wait_until("listar", |ui| ui.shows("Pull request 14: Aceita cupom de desconto"));
    ui.park_pointer();
    ui.shot("672-lista-de-prs");
    ui.click("Pull requests exibidas");
    ui.click("Minhas");
    assert_eq!(ui.pulls(|it| it.shown().len()), 1);
    ui.click("Pull request 12: Calcula o frete");
    ui.wait_until("abrir", |ui| ui.shows("#12 Calcula o frete"));
    ui.click("Comentário");
    ui.type_text("Vou rever.");
    ui.click("Comentar");
    ui.wait_until("comentar", |ui| ui.pulls(|it| it.details().unwrap().events.len() == 2));
    ui.shot("674-conversa-da-pr");

    ui.click("Arquivo Program.cs, 1 comentário");
    ui.wait_until("mostrar o comentário", |ui| ui.shows("bia: Por que quatro?"));
    ui.click("Responder");
    ui.type_text("Porque o frete conta como item.");
    ui.click("Enviar resposta");
    let answered = vec!["Por que quatro?".to_owned(), "Porque o frete conta como item.".into()];
    ui.wait_until("responder", |ui| ui.conversations() == [(2, answered.clone())]);

    let panel = ui.read_editor(|editor, _| editor.pulls().unwrap().clone());
    let place = LinePlace { path: "Program.cs".into(), side: Side::Right, line: 3 };
    ui.with(|window, cx| panel.update(cx, |it, cx| it.write_on_line(place, window, cx)));
    ui.settle();
    ui.click(LINE);
    ui.type_text("Falta somar aqui.");
    ui.shot("673-comentario-em-linha");
    ui.click("Comentar na linha");
    let last = (3, vec!["Falta somar aqui.".to_owned()]);
    ui.wait_until("comentar na linha", |ui| ui.conversations().get(1) == Some(&last));

    ui.click("Arquivo logo.png");
    ui.click("Fazer checkout da branch");
    ui.wait_until("trocar", |ui| ui.status().branch.as_deref() == Some("feature/frete"));
    assert_eq!(
        fs::read_to_string(home.join("Program.cs")).unwrap().lines().nth(1),
        Some("var itens = 4;")
    );
}
