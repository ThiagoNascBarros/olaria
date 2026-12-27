//! Web (OLARIA-069): the language servers of CSS, HTML, JavaScript and TypeScript, and the
//! "Gerenciador de Pontos de Extremidade" with "Gerar solicitação".
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf};

use common::Ui;
use olaria::{
    actions::{FormatDocument, ShowEndpoints},
    views::editor::{EditorEvent, OutputSource},
};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
  </PropertyGroup>
</Project>
"#;

const PROGRAM: &str = r#"var builder = WebApplication.CreateBuilder(args);
builder.Services.AddControllers();
var app = builder.Build();

app.MapGet("/", () => "Loja");
var pedidos = app.MapGroup("/pedidos");
pedidos.MapGet("/{id:int}", (int id) => new { id });
pedidos.MapPost("/", (Pedido pedido) => pedido);
pedidos.MapDelete("/{id:int}", (int id) => Results.NoContent());

app.MapControllers();
app.Run();

record Pedido(int Id, string Cliente);
"#;

const CONTROLLER: &str = r#"using Microsoft.AspNetCore.Mvc;

namespace Loja.Api.Controllers;

[ApiController]
[Route("api/[controller]")]
public class ProdutosController : ControllerBase
{
    [HttpGet]
    public IEnumerable<string> Listar() => ["vaso", "prato"];

    [HttpPut("{id}")]
    public IActionResult Atualizar(int id, string nome) => NoContent();
}
"#;

const LAUNCH: &str = r#"{
  "profiles": {
    "http": {
      "commandName": "Project",
      "applicationUrl": "http://localhost:5080"
    }
  }
}
"#;

fn open_web() -> (Ui, PathBuf) {
    let mut ui = Ui::new();
    let folder = ui.home.join("Loja.Api");
    fs::create_dir_all(folder.join("Controllers")).unwrap();
    fs::create_dir_all(folder.join("Properties")).unwrap();
    fs::create_dir_all(folder.join("wwwroot/css")).unwrap();
    fs::write(folder.join("Loja.Api.csproj"), PROJECT).unwrap();
    fs::write(folder.join("Program.cs"), PROGRAM).unwrap();
    fs::write(folder.join("Controllers/ProdutosController.cs"), CONTROLLER).unwrap();
    fs::write(folder.join("Properties/launchSettings.json"), LAUNCH).unwrap();
    ui.open_solution(folder.join("Loja.Api.csproj"));
    (ui, folder)
}

impl Ui {
    fn endpoint_labels(&mut self) -> Vec<String> {
        self.read_editor(|editor, cx| {
            let panel = editor.endpoints_panel();
            let endpoints = panel.map(|panel| panel.read(cx).endpoints().to_vec());
            endpoints.unwrap_or_default().iter().map(|it| it.label()).collect()
        })
    }

    fn open_path(&mut self, path: PathBuf) {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor.update(cx, |_, cx| cx.emit(EditorEvent::OpenFile(path)));
        });
        self.settle();
    }

    fn active_text(&mut self) -> String {
        self.read_editor(|editor, cx| {
            editor.active().map(|panel| panel.read(cx).text(cx).to_string()).unwrap_or_default()
        })
    }

    fn language_output(&mut self) -> String {
        self.read_editor(|editor, cx| editor.output().read(cx).text_of(OutputSource::Language))
    }

    fn diagnostics(&mut self) -> usize {
        self.read_editor(|editor, cx| {
            let panel = editor.active();
            let editor = panel.map(|panel| panel.read(cx).editor().clone());
            editor.and_then(|editor| editor.read(cx).diagnostics().map(|it| it.len())).unwrap_or(0)
        })
    }
}

#[test]
fn endpoints_explorer_generates_requests() {
    let (mut ui, folder) = open_web();
    ui.act(ShowEndpoints);
    ui.wait_until("os pontos de extremidade aparecerem", |ui| ui.endpoint_labels().len() == 6);
    assert_eq!(
        ui.endpoint_labels(),
        [
            "GET /",
            "GET /api/Produtos",
            "PUT /api/Produtos/{id}",
            "POST /pedidos",
            "DELETE /pedidos/{id:int}",
            "GET /pedidos/{id:int}",
        ]
    );
    ui.click("GET /pedidos/{id:int}");
    ui.shot("650-pontos-de-extremidade");

    ui.click("Gerar solicitação GET /pedidos/{id:int}");
    let http = folder.join("Loja.Api.http");
    ui.wait_until("o .http abrir", |ui| ui.active_text().contains("GET {{"));
    assert_eq!(
        fs::read_to_string(&http).unwrap(),
        "@Loja_Api_HostAddress = http://localhost:5080\n\nGET {{Loja_Api_HostAddress}}/pedidos/{id:int}\nAccept: application/json\n\n###\n"
    );
    ui.click("POST /pedidos");
    ui.click("Gerar solicitação POST /pedidos");
    ui.wait_until("a segunda solicitação", |ui| ui.active_text().contains("POST {{"));
    assert!(fs::read_to_string(&http).unwrap().contains("Content-Type: application/json"));
    ui.shot("651-solicitacao-gerada");

    // A double click opens the code of the endpoint.
    ui.double_click("PUT /api/Produtos/{id}");
    ui.wait_until("o controlador abrir", |ui| {
        ui.active_text().contains("class ProdutosController")
    });
}

#[test]
#[ignore = "instala os servidores com o npm"]
fn css_and_typescript_have_errors_and_formatting() {
    let (mut ui, folder) = open_web();
    let css = folder.join("wwwroot/css/site.css");
    fs::write(&css, "body{colr:red;margin:0}\n").unwrap();
    ui.open_path(css);
    ui.wait_seconds(120, "o servidor de CSS ficar pronto", |ui| {
        let output = ui.language_output();
        assert!(!output.contains("CSS: erro"), "{output}");
        output.contains("CSS: pronto.")
    });
    ui.wait_seconds(30, "o erro do CSS aparecer", |ui| ui.diagnostics() > 0);
    ui.shot("652-css-com-erro");
    ui.act(FormatDocument);
    ui.wait_until("o CSS ser formatado", |ui| ui.active_text().contains("body {\n"));
    ui.shot("654-css-formatado");

    let script = folder.join("wwwroot/app.ts");
    fs::write(&script, "const total: number = \"dez\";\nexport { total };\n").unwrap();
    ui.open_path(script);
    ui.wait_seconds(120, "o erro do TypeScript aparecer", |ui| ui.diagnostics() > 0);
    ui.shot("653-typescript-com-erro");
}
