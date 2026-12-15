//! Web: Hot Reload e arquivos `.http` com um servidor ASP.NET de verdade.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{
    fs,
    io::{Read as _, Write as _},
    net::TcpListener,
    process::Command,
};

use common::Ui;
use olaria::views::editor::EditorView;
use olaria_core::dotnet::Dotnet;

impl Ui {
    fn editor<R>(&mut self, read: impl FnOnce(&EditorView, &gpui_kit::App) -> R) -> R {
        let workspace = self.workspace.clone();
        self.with(|_, cx| read(workspace.read(cx).editor().unwrap().read(cx), cx))
    }

    /// Código e corpo da última resposta.
    fn response(&mut self) -> Option<(u16, String)> {
        self.editor(|editor, cx| {
            let response = editor.response()?.read(cx).response()?;
            Some((response.code, response.body.clone()))
        })
    }
}

#[test]
fn margin_sends_the_request_as_typed() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut received = [0; 2048];
        let size = stream.read(&mut received).unwrap();
        let body = "{\"total\":228.00,\"itens\":[{\"nome\":\"Vaso\"}]}";
        let length = body.len();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\
             Connection: close\r\n\r\n{body}"
        )
        .unwrap();
        String::from_utf8_lossy(&received[..size]).into_owned()
    });
    let mut ui = Ui::new();
    fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
    let text = format!(
        "@host = http://{address}\n\n### Fechar um pedido\nGET {{{{host}}}}/pedidos/42\n\
         Accept: application/json\n"
    );
    fs::write(ui.home.join("loja.http"), text).unwrap();
    ui.open_solution(ui.home.join("Loja.csproj"));
    ui.double_click("loja.http");
    let position = ui.editor(|editor, cx| {
        let state = editor.active().unwrap().read(cx).editor().read(cx);
        let row = state.row_bounds(3).unwrap();
        gpui_kit::point(row.left() + gpui_kit::px(12.), row.center().y)
    });
    ui.click_at(position, 1);
    ui.wait_until("a resposta chegar", |ui| ui.response().is_some());
    assert_eq!(ui.response().unwrap().0, 200);
    assert!(server.join().unwrap().starts_with("GET /pedidos/42 HTTP/1.1"));
    ui.shot("70-http");
}

#[test]
#[ignore = "usa o SDK do .NET"]
fn hot_reload_applies_what_is_saved() {
    let mut ui = Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
    let folder = ui.home.join("Loja");
    let created =
        Command::new("dotnet").args(["new", "web", "-n", "Loja", "-o"]).arg(&folder).output();
    assert!(created.unwrap().status.success());
    // Uma porta livre, para não esbarrar em outro servidor desta máquina.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let settings = format!(
        "{{\"profiles\": {{\"http\": {{\"commandName\": \"Project\", \
         \"applicationUrl\": \"http://localhost:{port}\"}}}}}}"
    );
    fs::write(folder.join("Properties/launchSettings.json"), settings).unwrap();
    let program = |text: &str| {
        format!(
            "var app = WebApplication.CreateBuilder(args).Build();\n\
             app.MapGet(\"/\", () => Barro.Nome());\napp.Run();\n\n\
             static class Barro\n{{\n    public static string Nome() => \"{text}\";\n}}\n"
        )
    };
    fs::write(folder.join("Program.cs"), program("cru")).unwrap();
    fs::write(folder.join("loja.http"), format!("GET http://localhost:{port}/\n")).unwrap();
    ui.open_solution(folder.join("Loja.csproj"));
    ui.double_click("loja.http");

    ui.click("Iniciar com Hot Reload");
    ui.wait_until("o servidor ouvir", |ui| ui.terminal().contains("Now listening on"));
    ui.double_click("loja.http");
    ui.press("ctrl-alt-r");
    ui.wait_until("a primeira resposta", |ui| ui.response() == Some((200, "cru".into())));

    let starts = |ui: &mut Ui| ui.terminal().matches("Now listening on").count();
    let (mut attempts, mut text, mut started) = (0, String::new(), 0);
    ui.wait_until("uma alteração valer sem reiniciar", |ui| {
        // O dotnet watch pode perder a primeira alteração, ou reiniciar por causa dela, se ela
        // chega antes de ele terminar de ler o projeto. Só um texto novo conta como outra.
        if attempts % 80 == 0 {
            text = format!("cozido {attempts}");
            started = starts(ui);
            fs::write(folder.join("Program.cs"), program(&text)).unwrap();
        }
        attempts += 1;
        ui.press("ctrl-alt-r");
        ui.response() == Some((200, text.clone())) && starts(ui) == started
    });
    ui.shot("71-hot-reload");
    ui.click("Parar");
    ui.wait_until("o servidor sair", |_| {
        std::net::TcpStream::connect(("127.0.0.1", port)).is_err()
    });
}
