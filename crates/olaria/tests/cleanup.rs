//! The designer of `.editorconfig` and the cleanup profiles (OLARIA-044) without a language server,
//! and the cleanup with Roslyn: `cargo test -p olaria --test cleanup -- --ignored`.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::Ui;
use olaria::{
    actions::{CleanupOnSave, ConfigureCleanup, RunCleanup, Save, Stop, UseCleanupProfile},
    integrations::language::LanguageStatus,
};
use olaria_core::language::cleanup::Fixer;

const VAR: &str = "Preferências de 'var': Para tipos internos";
const STYLE: &str = "# Regras do time\nroot = true\n\n[*.cs]\nindent_size = 4\n\
    csharp_style_var_for_built_in_types = false:suggestion # combinado\n\n[*.sh]\nend_of_line = lf\n";

fn read(folder: &Path, name: &str) -> String {
    fs::read_to_string(folder.join(name)).unwrap()
}

/// Opens a value of the designer and picks another.
fn choose(ui: &mut Ui, preference: &str, value: &str) {
    ui.click(preference);
    ui.click(value);
    ui.settle();
}

fn open_style(text: &str) -> (Ui, PathBuf) {
    let (mut ui, folder) = Ui::open_console("Console.WriteLine();\n");
    fs::write(folder.join(".editorconfig"), text).unwrap();
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let explorer = workspace.read(cx).editor().unwrap().read(cx).explorer().clone();
        explorer.update(cx, |explorer, cx| explorer.reload_dir(&folder, cx));
    });
    ui.wait_until("o arquivo aparecer na árvore", |ui| ui.shows(".editorconfig"));
    ui.double_click(".editorconfig");
    ui.wait_until("o designer abrir", |ui| ui.shows(VAR));
    (ui, folder)
}

#[test]
fn the_designer_changes_one_line_and_undoes_it() {
    let (mut ui, folder) = open_style(STYLE);
    choose(&mut ui, VAR, "Preferir 'var'");
    let changed = STYLE.replace("false:suggestion", "true:suggestion");
    ui.wait_until("o valor mudar", |_| read(&folder, ".editorconfig") == changed);
    ui.settle();
    choose(&mut ui, &format!("Severidade de {VAR}"), "Aviso");
    let warned = STYLE.replace("false:suggestion", "true:warning");
    ui.wait_until("a severidade mudar", |_| read(&folder, ".editorconfig") == warned);
    ui.settle();
    ui.shot("432-designer-editorconfig");

    let undo = "Desfazer a última mudança no .editorconfig";
    ui.click(undo);
    ui.wait_until("a severidade voltar", |_| read(&folder, ".editorconfig") == changed);
    ui.settle();
    ui.click(undo);
    ui.wait_until("o valor voltar", |_| read(&folder, ".editorconfig") == STYLE);
    ui.settle();

    // The rules of the installed SDK.
    ui.click("Analisadores");
    ui.fill("pesquisar-regras", "CA1822");
    ui.settle();
    assert!(ui.shows("CA1822: Mark members as static") && !ui.shows("Severidade de CA1000"));
    choose(&mut ui, "Severidade de CA1822", "Erro");
    let rule = "end_of_line = lf\n";
    let with_rule = "# combinado\ndotnet_diagnostic.CA1822.severity = error\n";
    let expected = STYLE.replace("# combinado\n", with_rule);
    assert!(expected.ends_with(rule));
    ui.wait_until("a regra ser escrita", |_| read(&folder, ".editorconfig") == expected);
    ui.settle();
    ui.fill("pesquisar-regras", "CA18");
    ui.settle();
    ui.shot("433-analisadores");

    ui.click("Convenções de nomenclatura");
    ui.click("Espaço em branco");
    assert!(ui.shows("Novas linhas: 'else' em uma linha nova"));

    // As text, and then closed, the designer comes back.
    ui.click("Editar como texto");
    ui.settle();
    assert!(!ui.shows("Editar como texto"));
    let workspace = ui.workspace.clone();
    let text = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.active().unwrap().read(cx).text(cx).to_string()
    });
    assert_eq!(text, expected);
    ui.click("Fechar .editorconfig");
    ui.settle();
    ui.double_click(".editorconfig");
    ui.wait_until("o designer voltar", |ui| ui.shows("Editar como texto"));
    ui.click("Fechar .editorconfig");
    ui.settle();
    assert!(!ui.shows("Editar como texto"));
}

#[test]
fn a_new_editorconfig_shows_in_the_tree_and_opens() {
    let (mut ui, folder) = Ui::open_console("Console.WriteLine();\n");
    ui.right_click("Loja");
    ui.hover("Adicionar");
    ui.click("Novo EditorConfig");
    ui.wait_until("o designer abrir", |ui| ui.shows("Editar como texto"));
    assert!(ui.shows(".editorconfig"));
    assert!(read(&folder, ".editorconfig").contains("[*.cs]\nindent_size = 4\n"));
    // Written after what the file already has.
    choose(&mut ui, VAR, "Preferir 'var'");
    let line = "indent_size = 4\ncsharp_style_var_for_built_in_types = true\n";
    ui.wait_until("o valor mudar", |_| read(&folder, ".editorconfig").ends_with(line));
}

#[test]
fn the_profiles_are_edited_and_saved() {
    let (mut ui, _) = Ui::open_console("Console.WriteLine();\n");
    let workspace = ui.workspace.clone();
    let options =
        |ui: &mut Ui| ui.with(|_, cx| workspace.read(cx).settings().language.cleanup.clone());
    ui.act(ConfigureCleanup);
    ui.click("Incluir: Adicionar chaves");
    ui.click("Tirar: Remover usings desnecessários");
    ui.shot("431-perfis");
    ui.click("Cancelar");
    ui.settle();
    assert_eq!(options(&mut ui), Default::default());

    ui.act(ConfigureCleanup);
    ui.click("Perfil 2");
    ui.click("Incluir: Aplicar preferências de 'var'");
    ui.click("OK");
    ui.settle();
    ui.act(UseCleanupProfile(1));
    ui.act(CleanupOnSave);
    let saved = options(&mut ui);
    assert!(saved.active().contains(&Fixer::Var) && saved.on_save);
    assert!(!saved.profiles[0].contains(&Fixer::Var));
}

const VENDA: &str = "\
using System.Text;
using Loja.Itens;
using System.Globalization;

namespace Loja;

class Venda
{
    private int total = 1;

    public string Nome(Item item)
    {
        string prefixo = \"R$\";
        if (total > 0) return prefixo + item.Preco.ToString(CultureInfo.InvariantCulture);
        return   prefixo;
    }
}
";

const LIMPA: &str = "\
using System.Globalization;
using Loja.Itens;

namespace Loja;

class Venda
{
    private int total = 1;

    public string Nome(Item item)
    {
        string prefixo = \"R$\";
        if (total > 0) return prefixo + item.Preco.ToString(CultureInfo.InvariantCulture);
        return prefixo;
    }
}
";

const COMPLETA: &str = "\
using System.Globalization;
using Loja.Itens;

namespace Loja;

internal class Venda
{
    private readonly int total = 1;

    public string Nome(Item item)
    {
        var prefixo = \"R$\";
        if (total > 0)
        {
            return prefixo + item.Preco.ToString(CultureInfo.InvariantCulture);
        }

        return prefixo;
    }
}
";

const ITEM: &str =
    "using System.Text;\n\nnamespace Loja.Itens;\n\npublic record Item(decimal Preco);\n";
const GERADO: &str = "// <auto-generated />\nusing System.Text;\n\nnamespace Loja;\n";

#[test]
#[ignore = "usa o Roslyn"]
fn cleans_with_the_server() {
    let (mut ui, folder) = Ui::open_console("Console.WriteLine();\n");
    fs::write(folder.join("Venda.cs"), VENDA).unwrap();
    fs::write(folder.join("Item.cs"), ITEM.replace('\n', "\r\n")).unwrap();
    fs::write(folder.join("Gerado.cs"), GERADO).unwrap();
    let style = "root = true\n\n[*.cs]\nindent_size = 4\n\
        csharp_style_var_for_built_in_types = true\n";
    fs::write(folder.join(".editorconfig"), style).unwrap();
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let explorer = workspace.read(cx).editor().unwrap().read(cx).explorer().clone();
        explorer.update(cx, |explorer, cx| explorer.reload_dir(&folder, cx));
    });
    ui.wait_until("o arquivo aparecer na árvore", |ui| ui.shows("Venda.cs"));
    ui.double_click("Venda.cs");
    ui.settle();
    ui.wait_seconds(240, "o C# ficar pronto", |ui| {
        ui.with(|_, cx| workspace.read(cx).language_status(cx) == Some(LanguageStatus::Ready))
    });
    let panel =
        ui.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone());
    let text = |ui: &mut Ui| ui.with(|_, cx| panel.read(cx).text(cx).to_string());

    // The first profile, in one undo step.
    ui.press("ctrl-k ctrl-e");
    ui.wait_until("a limpeza terminar", |ui| text(ui) != VENDA);
    assert_eq!(text(&mut ui), LIMPA);
    ui.press("ctrl-z");
    assert_eq!(text(&mut ui), VENDA);

    // The second follows the preferences of the file.
    ui.act(ConfigureCleanup);
    ui.click("Perfil 2");
    ui.click("Incluir: Aplicar preferências de 'var'");
    ui.click("OK");
    ui.settle();
    ui.act(UseCleanupProfile(1));
    ui.shot("430a-limpeza-antes");
    ui.act(RunCleanup);
    ui.wait_until("a limpeza terminar", |ui| text(ui) != VENDA);
    assert_eq!(text(&mut ui), COMPLETA);
    ui.shot("430b-limpeza-depois");
    ui.press("ctrl-z");
    assert_eq!(text(&mut ui), VENDA);

    // Saving runs the first one.
    ui.act(CleanupOnSave);
    ui.press("end");
    ui.type_text(" ");
    ui.act(Save);
    ui.wait_until("o arquivo ser salvo limpo", |_| read(&folder, "Venda.cs") == LIMPA);
    ui.settle();

    // The project: the open file in its tab, the closed one on disk with its line endings.
    ui.right_click("Loja");
    ui.hover("Analisar e Limpar Código");
    ui.shot("434-menu-limpar-projeto");
    ui.click("Executar Limpeza de Código");
    // Stopped at once, no file is left halfway.
    ui.act(Stop);
    ui.wait_until("a limpeza parar", |ui| ui.output().contains("Limpeza cancelada: 0 arquivos"));
    assert_eq!(read(&folder, "Item.cs"), ITEM.replace('\n', "\r\n"));

    ui.right_click("Loja");
    ui.hover("Analisar e Limpar Código");
    ui.click("Executar Limpeza de Código");
    ui.wait_until("a limpeza do projeto terminar", |ui| ui.output().contains("Limpeza concluída"));
    let output = ui.output();
    assert!(output.contains("2 arquivos alterados"), "{output}");
    let item = ITEM.replace("using System.Text;\n\n", "").replace('\n', "\r\n");
    assert_eq!(read(&folder, "Item.cs"), item);
    assert_eq!(text(&mut ui), COMPLETA);
    assert_eq!(read(&folder, "Gerado.cs"), GERADO);
    ui.shot("435-limpeza-do-projeto");

    // A severity changed in the designer changes the error list.
    ui.press("ctrl-z");
    assert_eq!(text(&mut ui), LIMPA);
    ui.double_click(".editorconfig");
    ui.wait_until("o designer abrir", |ui| ui.shows(VAR));
    choose(&mut ui, &format!("Severidade de {VAR}"), "Aviso");
    ui.wait_until("o aviso aparecer na lista", |ui| {
        ui.errors().iter().any(|error| error.contains("IDE0007"))
    });
}

/// Saving never waits for a server that is not there.
#[test]
fn saving_without_the_server_only_saves() {
    let mut ui = Ui::new();
    let folder = ui.home.join("Loja");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("Loja.csproj"), "<Project Sdk=\"Microsoft.NET.Sdk\"/>").unwrap();
    fs::write(folder.join("Venda.cs"), VENDA).unwrap();
    ui.open_solution(folder.join("Loja.csproj"));
    ui.double_click("Venda.cs");
    ui.act(CleanupOnSave);
    ui.type_text("//");
    ui.act(Save);
    ui.wait_until("o arquivo ser salvo", |_| read(&folder, "Venda.cs") == format!("//{VENDA}"));
}
