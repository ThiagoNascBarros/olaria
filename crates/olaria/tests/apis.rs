//! Class View, the Object Browser and code without source (OLARIA-048). The ones with Roslyn:
//! `cargo test -p olaria --test apis -- --ignored`.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::Ui;
use gpui_kit::{Entity, component::input};
use olaria::{
    actions::{LanguageOption, Save, SetLanguageOption, ShowClassView, ShowObjectBrowser},
    integrations::language::LanguageStatus,
    views::editor::{ApiBrowser, ApiScope, ApiView, DocumentPanel, EditorEvent},
};
use olaria_core::dotnet::Dotnet;

const PEDIDO: &str = "namespace Loja.Modelos;

/// <summary>O que todo documento tem.</summary>
public abstract class Documento
{
    public int Numero { get; init; }
}

/// <summary>Um pedido da loja.</summary>
public class Pedido : Documento
{
    private readonly List<decimal> itens = [];

    public decimal Total => itens.Sum();

    public event Action? Mudou;

    public Pedido(string cliente) => Cliente = cliente;

    public string Cliente { get; }

    /// <summary>Soma um valor ao <see cref=\"Total\"/>.</summary>
    public void Somar(decimal valor)
    {
        itens.Add(valor);
        Mudou?.Invoke();
    }
}
";

const EXPRESSO: &str = "namespace Loja.Modelos;

public class PedidoExpresso(string cliente) : Pedido(cliente);

public enum Situacao { Aberto, Pago }
";

const PROGRAM: &str = "using System.Text.Json;

var texto = JsonSerializer.Serialize(new { Nome = \"Ana\" });
Console.WriteLine(texto);
";

struct Shop {
    ui: Ui,
    folder: PathBuf,
}

impl Shop {
    fn open(mut ui: Ui) -> Self {
        let folder = ui.home.join("Loja");
        let files = [
            (
                "Loja.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><OutputType>Exe</OutputType>\
                 <TargetFramework>net10.0</TargetFramework><ImplicitUsings>enable\
                 </ImplicitUsings><Nullable>enable</Nullable></PropertyGroup></Project>",
            ),
            ("Program.cs", PROGRAM),
            ("Modelos/Pedido.cs", PEDIDO),
            ("Modelos/PedidoExpresso.cs", EXPRESSO),
        ];
        for (name, text) in files {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        ui.open_solution(folder.join("Loja.csproj"));
        Self { ui, folder }
    }

    fn with_server() -> Self {
        let ui = Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
        let mut shop = Self::open(ui);
        shop.open_file("Program.cs");
        let workspace = shop.ui.workspace.clone();
        shop.ui.wait_seconds(240, "o servidor de C# ficar pronto", |ui| {
            ui.with(|_, cx| workspace.read(cx).language_status(cx) == Some(LanguageStatus::Ready))
        });
        let panel = shop.panel();
        shop.ui.wait_until("as cores do C# aparecerem", |ui| {
            ui.with(|_, cx| !panel.read(cx).semantic_ranges(cx).is_empty())
        });
        shop
    }

    /// The restore of a project that uses the package `Vendas`.
    fn restore_package(&self) {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../olaria-core/tests/fixtures/metadata/Loja.dll");
        let library = self.ui.home.join("nuget/vendas/1.0.0/lib/net10.0/Vendas.dll");
        fs::create_dir_all(library.parent().unwrap()).unwrap();
        fs::copy(&fixture, &library).unwrap();
        fs::copy(fixture.with_extension("xml"), library.with_extension("xml")).unwrap();
        let json = format!(
            r#"{{"targets": {{"net10.0": {{"Vendas/1.0.0": {{"type": "package",
                "compile": {{"lib/net10.0/Vendas.dll": {{}}}}}}}}}},
              "libraries": {{"Vendas/1.0.0": {{"path": "vendas/1.0.0"}}}},
              "packageFolders": {{"{}/nuget": {{}}}},
              "project": {{"frameworks": {{"net10.0": {{}}}}}}}}"#,
            self.ui.home.display()
        );
        fs::create_dir_all(self.folder.join("obj")).unwrap();
        fs::write(self.folder.join("obj/project.assets.json"), json).unwrap();
    }

    fn open_file(&mut self, name: &str) {
        let (workspace, path) = (self.ui.workspace.clone(), self.folder.join(name));
        self.ui.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor.update(cx, |_, cx| cx.emit(EditorEvent::OpenFile(path)));
        });
        self.wait_active(name);
    }

    fn wait_active(&mut self, name: &str) {
        let workspace = self.ui.workspace.clone();
        self.ui.wait_until(name, |ui| {
            ui.with(|_, cx| {
                let editor = workspace.read(cx).editor().unwrap().read(cx);
                let active = editor.active().map(|panel| panel.read(cx).document().path());
                active.is_some_and(|path| path.ends_with(name))
            })
        });
    }

    fn panel(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.ui.workspace.clone();
        self.ui
            .with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    fn text(&mut self) -> String {
        let panel = self.panel();
        self.ui.with(|_, cx| panel.read(cx).text(cx).to_string())
    }

    /// The line the cursor is in.
    fn line(&mut self) -> String {
        let panel = self.panel();
        let (text, row) =
            self.ui.with(|_, cx| (panel.read(cx).text(cx), panel.read(cx).cursor(cx).0));
        text.lines().nth(row as usize - 1).unwrap_or_default().trim().to_owned()
    }

    fn put_cursor(&mut self, word: &str) {
        let (panel, at) = (self.panel(), self.text().find(word).unwrap() + 1);
        self.ui.with(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.editor().clone().update(cx, |editor, cx| {
                    editor.set_selected_range(at..at, cx);
                    editor.focus(window, cx);
                });
            });
        });
        self.ui.settle();
    }

    fn view(&mut self, view: ApiView) -> Entity<ApiBrowser> {
        let workspace = self.ui.workspace.clone();
        self.ui.with(|_, cx| {
            workspace.read(cx).editor().unwrap().read(cx).api_view(view).unwrap().clone()
        })
    }

    fn rows(&mut self, view: ApiView) -> Vec<String> {
        let view = self.view(view);
        self.ui.with(|_, cx| {
            let rows = view.read(cx).rows().iter();
            rows.map(|row| format!("{}{}", "  ".repeat(row.depth), row.label)).collect()
        })
    }

    fn members(&mut self, view: ApiView) -> Vec<String> {
        let view = self.view(view);
        self.ui.with(|_, cx| view.read(cx).members().iter().map(|it| it.label.clone()).collect())
    }

    fn wait_row(&mut self, view: ApiView, row: &str) {
        let panel = self.view(view);
        self.ui.wait_until(row, |ui| {
            ui.with(|_, cx| panel.read(cx).rows().iter().any(|it| it.label == row))
        });
    }

    fn everything(&mut self) {
        let view = self.view(ApiView::Objects);
        self.ui.with(|_, cx| view.update(cx, |it, cx| it.set_scope(ApiScope::Everything, cx)));
        self.ui.settle();
    }
}

#[test]
fn class_view_shows_the_types_and_follows_a_save() {
    let mut shop = Shop::open(Ui::new());
    let classes = ApiView::Classes;
    shop.ui.act(ShowClassView);
    shop.wait_row(classes, "Loja.Modelos");
    assert_eq!(shop.rows(classes), ["Loja", "  Loja.Modelos"]);
    shop.ui.click("Expandir Loja.Modelos");
    shop.ui.click("Expandir Documento");
    shop.ui.click("Expandir Tipos derivados");
    assert_eq!(
        shop.rows(classes),
        [
            "Loja",
            "  Loja.Modelos",
            "    Documento",
            "      Tipos derivados",
            "        Pedido",
            "    Pedido",
            "    PedidoExpresso",
            "    Situacao",
        ]
    );
    shop.ui.press("down down down down down");
    let members = [
        "Pedido(string)",
        "Cliente : string",
        "itens : List<decimal>",
        "Mudou : Action?",
        "Somar(decimal)",
        "Total : decimal",
    ];
    assert_eq!(shop.members(classes), members);
    shop.ui.park_pointer();
    shop.ui.shot("471-exibicao-de-classes");
    shop.ui.double_click("Membro: Somar(decimal)");
    shop.wait_active("Pedido.cs");
    assert_eq!(shop.line(), "public void Somar(decimal valor)");

    // Another member, only seen once it is saved.
    shop.ui.press("home");
    shop.ui.type_text("public void Zerar() { }\n");
    assert_eq!(shop.members(classes), members);
    shop.ui.act(Save);
    let view = shop.view(classes);
    shop.ui.wait_until("o membro novo aparecer", |ui| {
        ui.with(|_, cx| view.read(cx).members().iter().any(|it| it.label == "Zerar()"))
    });

    // The search opens the way to a member.
    shop.ui.fill("api-search", "expresso");
    assert_eq!(shop.rows(classes), ["Loja", "  Loja.Modelos", "    PedidoExpresso"]);
}

#[test]
fn the_object_browser_reads_the_packages_of_the_project() {
    let mut shop = Shop::open(Ui::new());
    shop.restore_package();
    let objects = ApiView::Objects;
    shop.ui.act(ShowObjectBrowser);
    shop.wait_row(objects, "Loja.Modelos");
    shop.everything();
    shop.wait_row(objects, "Vendas");
    shop.ui.click("Expandir Vendas");
    // The namespace of the library is also `Loja`, the name of the project.
    let view = shop.view(objects);
    shop.ui.wait_until("os tipos do pacote", |ui| {
        ui.with(|_, cx| view.read(cx).rows().iter().filter(|it| it.label == "Loja").count() == 2)
    });
    shop.ui.fill("api-search", "somar");
    shop.wait_row(objects, "Venda<T>");
    shop.ui.click("API: Venda<T>");
    assert!(shop.ui.shows("public class Venda<T>"));
    assert!(shop.ui.shows("Resumo: Uma venda da loja."));
    shop.ui.click("Membro: Somar<U>(ref decimal, out U, List<T[]>, params int[])");
    assert!(shop.ui.shows("Resumo: Soma um valor a Venda.Total."));
    // The code of the solution opens without the server.
    shop.ui.click("API: Pedido");
    shop.ui.double_click("Membro: Somar(decimal)");
    shop.wait_active("Pedido.cs");
    shop.ui.act(ShowObjectBrowser);
    shop.ui.click("Fechar Pesquisador de Objetos");
    let workspace = shop.ui.workspace.clone();
    assert!(shop.ui.with(|_, cx| {
        workspace.read(cx).editor().unwrap().read(cx).api_view(ApiView::Objects).is_none()
    }));
}

#[test]
#[ignore = "usa o Roslyn e o SDK"]
fn code_of_a_library_opens_for_reading() {
    let mut shop = Shop::with_server();
    shop.put_cursor("JsonSerializer.");
    shop.ui.act(input::GoToDefinition);
    shop.wait_active("JsonSerializer.cs");
    let panel = shop.panel();
    let title = shop.ui.with(|_, cx| panel.read(cx).title().to_string());
    assert_eq!(title, "JsonSerializer [descompilado]");
    let strip =
        "Este código foi descompilado de System.Text.Json 10.0.0.0. Não é a fonte original.";
    assert!(shop.ui.shows(strip));
    let before = shop.text();
    shop.ui.shot("470-descompilado");
    shop.ui.type_text("x");
    shop.ui.press("ctrl-d");
    assert_eq!(shop.text(), before);
    // Not in what comes back the next time.
    shop.ui.wait_until("a sessão ser guardada", |ui| ui.saved_sessions().contains("Program.cs"));
    assert!(!shop.ui.saved_sessions().contains("JsonSerializer"));

    // From the Object Browser, whose type no file of the project mentions.
    let objects = ApiView::Objects;
    shop.ui.act(ShowObjectBrowser);
    shop.wait_row(objects, "Loja");
    shop.everything();
    shop.wait_row(objects, "System.Text.Json");
    shop.ui.fill("api-search", "Utf8JsonWriter");
    shop.wait_row(objects, "Utf8JsonWriter");
    shop.ui.click("API: Utf8JsonWriter");
    shop.ui.click("Membro: Flush()");
    shop.ui.park_pointer();
    shop.ui.shot("472-pesquisador-de-objetos");
    shop.ui.double_click("Membro: Flush()");
    shop.wait_active("Utf8JsonWriter.cs");
    assert_eq!(shop.line(), "public void Flush()");

    // Without decompiling, only the signatures.
    shop.ui.act(SetLanguageOption(LanguageOption::DecompiledSources));
    shop.ui.act(SetLanguageOption(LanguageOption::PackageSources));
    shop.open_file("Program.cs");
    shop.put_cursor("Console.");
    shop.ui.act(input::GoToDefinition);
    shop.wait_active("Console.cs");
    let panel = shop.panel();
    let title = shop.ui.with(|_, cx| panel.read(cx).title().to_string());
    assert_eq!(title, "Console [metadados]");
}
