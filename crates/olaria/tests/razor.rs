//! C# inside Razor (OLARIA-046), with Roslyn: `cargo test -p olaria --test razor -- --ignored`.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::fs;

use common::Ui;
use gpui_kit::{Entity, component::input, test::TestWindowExt as _};
use olaria::{
    actions::{FormatDocument, ShowProblems},
    integrations::language::LanguageStatus,
    views::editor::{DocumentPanel, EditorEvent},
};
use olaria_core::dotnet::Dotnet;

const HOME: &str = r#"@page "/"
@using Loja.Modelos

<h1>Pedidos</h1>

@* A lista do dia *@
@foreach (var pedido in pedidos)
{
<p class="linha">@pedido.Cliente: @pedido.Total.ToString("C")</p>
}

<Contador Inicio="3" />
<button @onclick="Somar">Somar @total</button>

@code {
    private int total = 0; // de cliques
    private readonly List<Pedido> pedidos = [new("Ana", 12.5m)];

    private void Somar()
    {
        total++;
    }
}
"#;

const CONTADOR: &str = r#"<span class="contador">@Inicio</span>

@code {
    [Parameter] public int Inicio { get; set; }
    [Parameter] public string? Titulo { get; set; }
}
"#;

const EDITAR: &str = r#"@model Loja.Modelos.Pedido

<form asp-action="Salvar">
    <input asp-for="Cliente" />
    <p>@Model.Total</p>
</form>
"#;

struct Site {
    ui: Ui,
    folder: std::path::PathBuf,
}

impl Site {
    fn open(tab: &str) -> Self {
        let mut ui = Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
        let folder = ui.home.join("Loja");
        let files = [
            (
                "Loja.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk.Web\"><PropertyGroup><TargetFramework>net10.0\
                 </TargetFramework><ImplicitUsings>enable</ImplicitUsings><Nullable>enable\
                 </Nullable></PropertyGroup></Project>",
            ),
            (
                "Program.cs",
                "var builder = WebApplication.CreateBuilder(args);\nbuilder.Services\
                 .AddControllersWithViews();\nbuilder.Build().Run();\n",
            ),
            (
                "_Imports.razor",
                "@using Microsoft.AspNetCore.Components.Web\n@using Loja.Componentes\n",
            ),
            ("Inicio.razor", HOME),
            ("Componentes/Contador.razor", CONTADOR),
            ("Componentes/Contador.razor.css", ".contador { color: red; }\n"),
            (
                "Modelos/Pedido.cs",
                "namespace Loja.Modelos;\n\npublic record Pedido(string Cliente, decimal Total);\n",
            ),
            ("Views/_ViewImports.cshtml", "@addTagHelper *, Microsoft.AspNetCore.Mvc.TagHelpers\n"),
            ("Views/Editar.cshtml", EDITAR),
        ];
        for (name, text) in files {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        ui.open_solution(folder.join("Loja.csproj"));
        let mut site = Self { ui, folder };
        site.open_file(tab);
        let workspace = site.ui.workspace.clone();
        site.ui.wait_seconds(240, "o servidor de C# ficar pronto", |ui| {
            ui.with(|_, cx| workspace.read(cx).language_status(cx) == Some(LanguageStatus::Ready))
        });
        // The first answers come before the server reads the pages.
        let panel = site.panel();
        site.ui.wait_until("as cores do C# aparecerem", |ui| {
            ui.with(|_, cx| !panel.read(cx).semantic_ranges(cx).is_empty())
        });
        site
    }

    fn open_file(&mut self, name: &str) {
        let (workspace, path) = (self.ui.workspace.clone(), self.folder.join(name));
        self.ui.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor.update(cx, |_, cx| cx.emit(EditorEvent::OpenFile(path)));
        });
        self.ui.wait_until(name, |site| {
            site.with(|_, cx| {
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

    /// The word the cursor is in, `Contador` in `<Conta|dor`.
    fn title(&mut self) -> String {
        let panel = self.panel();
        let path = self.ui.with(|_, cx| panel.read(cx).document().path().to_path_buf());
        path.file_name().unwrap().to_string_lossy().into_owned()
    }

    /// Puts the cursor right after the first `text`.
    fn go_after(&mut self, text: &str) {
        let at = self.text().find(text).unwrap() + text.len();
        let panel = self.panel();
        self.ui.with(|window, cx| {
            let editor = panel.read(cx).editor().clone();
            editor.update(cx, |editor, cx| {
                editor.focus(window, cx);
                editor.set_selected_range(at..at, cx);
            });
        });
        self.ui.settle();
    }

    fn completions(&mut self) -> Vec<String> {
        let panel = self.panel();
        self.ui.with(|_, cx| {
            let editor = panel.read(cx).editor().read(cx);
            let menu = editor.completion_menu_state();
            let items = menu.items.iter().filter(|_| menu.open);
            items.map(|item| item.label.clone()).collect()
        })
    }

    fn wait_completion(&mut self, label: &str) {
        let panel = self.panel();
        self.ui.wait_until(label, |ui| {
            ui.with(|_, cx| {
                let editor = panel.read(cx).editor().read(cx);
                let menu = editor.completion_menu_state();
                menu.open && menu.items.iter().any(|item| item.label == label)
            })
        });
        self.ui.settle();
    }
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn components_have_colors_completions_and_errors() {
    let mut site = Site::open("Inicio.razor");
    // At first the server does not know the components yet.
    site.ui.wait_until("não haver erros", |ui| ui.errors().is_empty());
    site.ui.shot("450-razor-cores");

    // Components, their parameters and the HTML of the standard.
    site.go_after("<h1>Pedidos</h1>\n");
    site.ui.type_text("<Cont");
    site.wait_completion("Contador");
    site.ui.shot("451-completar-componente");
    site.ui.press("enter");
    site.ui.type_text(" Tit");
    site.wait_completion("Titulo");
    site.ui.press("enter");
    assert!(site.text().contains("<Contador Titulo=\"\""), "{}", site.text());
    site.ui.type_text("Hoje");
    assert!(site.text().contains("<Contador Titulo=\"Hoje\""), "{}", site.text());
    site.ui.press("right");
    site.ui.type_text(" />\n<sec");
    site.wait_completion("section");
    site.ui.press("enter");
    site.ui.type_text(">");
    site.ui.settle();
    assert!(site.text().contains("<section></section>"), "{}", site.text());

    // C# in the code block, and its error on the right line.
    site.go_after("        total++;\n");
    site.ui.type_text("        total.ToStr");
    site.wait_completion("ToString");
    site.ui.press("enter");
    site.ui.wait_until("o erro aparecer", |ui| ui.errors().contains(&"CS1002".to_owned()));
    site.ui.act(ShowProblems);
    site.ui.shot("452-erro-no-razor");
    site.ui.type_text("();");
    site.ui.wait_until("o erro sumir", |ui| ui.errors().is_empty());
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn components_are_formatted_found_and_renamed() {
    let mut site = Site::open("Inicio.razor");

    site.ui.act(FormatDocument);
    let panel = site.panel();
    site.ui.wait_until("formatar", |ui| ui.with(|_, cx| panel.read(cx).text(cx) != HOME));
    let expected = HOME.replace("<p class", "    <p class");
    assert_eq!(site.text(), expected);
    site.ui.press("ctrl-s");

    // The definition of a component is its file.
    site.go_after("<Conta");
    site.ui.act(input::GoToDefinition);
    let workspace = site.ui.workspace.clone();
    site.ui.wait_until("abrir o componente", |ui| {
        ui.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.active().unwrap().read(cx).document().path().ends_with("Contador.razor")
        })
    });

    // `F2` takes the files of the component along.
    site.open_file("Inicio.razor");
    site.go_after("<Conta");
    site.ui.press("f2");
    site.ui.with(|window, cx| window.input("Placar", cx));
    site.ui.press("enter");
    let folder = site.folder.join("Componentes");
    site.ui.wait_until("os arquivos mudarem de nome", |_| {
        folder.join("Placar.razor").exists() && folder.join("Placar.razor.css").exists()
    });
    let panel = site.panel();
    site.ui.wait_until("o uso mudar", |ui| {
        ui.with(|_, cx| panel.read(cx).text(cx).contains("<Placar Inicio"))
    });
    assert!(!folder.join("Contador.razor").exists());
    site.ui.settle();
    site.ui.shot("454-renomear-componente");
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn pages_have_tag_helpers() {
    let mut site = Site::open("Views/Editar.cshtml");
    assert!(site.ui.errors().is_empty(), "{:?}", site.ui.errors());
    site.go_after("<p>@Model.Total</p>\n");
    site.ui.type_text("    <input asp-");
    site.wait_completion("asp-for");
    site.ui.shot("453-cshtml-tag-helper");
    site.ui.type_text("fo");
    site.wait_completion("asp-for");
    site.ui.press("enter");
    site.ui.type_text("Cli");
    site.wait_completion("Cliente");
    site.ui.press("enter");
    assert!(site.text().contains("<input asp-for=\"Cliente\""), "{}", site.text());
}
