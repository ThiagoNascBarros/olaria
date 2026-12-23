//! The error list (OLARIA-045) with a build that is not real, and with Roslyn:
//! `cargo test -p olaria --test problems -- --ignored`.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::Command,
};

use common::Ui;
use olaria::{
    actions::{Build, LanguageOption, SetLanguageOption, ShowProblems},
    integrations::language::LanguageStatus,
};
use olaria_core::{dotnet::Dotnet, language::options::AnalysisScope};

/// Each row of the list as `code file:line`.
fn rows(ui: &mut Ui) -> Vec<String> {
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        let row = |problem: &olaria_core::language::problem::Problem| {
            let file = problem.path.file_name().unwrap().to_string_lossy();
            format!("{} {file}:{}", problem.code, problem.position.0 + 1)
        };
        editor.problems().read(cx).shown().rows.iter().map(row).collect()
    })
}

fn choose(ui: &mut Ui, button: &str, value: &str) {
    ui.click(button);
    ui.click(value);
    ui.settle();
}

fn active_text(ui: &mut Ui) -> String {
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.active().unwrap().read(cx).text(cx).to_string()
    })
}

/// Two projects and a `dotnet` whose build always finds the same errors.
fn two_projects() -> (Ui, PathBuf) {
    let mut ui = Ui::with_dotnet(|dir| {
        let path = dir.join("dotnet-falso");
        let home = dir.join("home");
        let home = home.display();
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in\n  build*)\n\
             echo \"{home}/Loja/Venda.cs(3,5): error CS0103: O nome 'totl' não existe [{home}/Loja/Loja.csproj]\"\n\
             echo \"{home}/Loja/Item.cs(1,7): warning CS0169: O campo 'x' nunca é usado [{home}/Loja/Loja.csproj]\"\n\
             echo \"{home}/Caixa/Caixa.cs(2,1): warning CS0219: A variável 'y' nunca é usada [{home}/Caixa/Caixa.csproj]\"\n\
             exit 1 ;;\n  *) exit 1 ;;\nesac\n"
        );
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        Dotnet::new(path)
    });
    let home = ui.home.clone();
    for (project, files) in [("Loja", ["Venda.cs", "Item.cs"]), ("Caixa", ["Caixa.cs", "Nota.cs"])]
    {
        fs::create_dir(home.join(project)).unwrap();
        let sdk = "<Project Sdk=\"Microsoft.NET.Sdk\"/>";
        fs::write(home.join(project).join(format!("{project}.csproj")), sdk).unwrap();
        for file in files {
            fs::write(home.join(project).join(file), "class A\n{\n    totl;\n}\n").unwrap();
        }
    }
    let solution = "<Solution>\n  <Project Path=\"Loja/Loja.csproj\" />\n  \
        <Project Path=\"Caixa/Caixa.csproj\" />\n</Solution>\n";
    fs::write(home.join("Tudo.slnx"), solution).unwrap();
    ui.open_solution(home.join("Tudo.slnx"));
    (ui, home)
}

#[test]
fn filters_orders_and_searches_the_errors_of_a_build() {
    let (mut ui, home) = two_projects();
    let git = |arguments: &[&str]| {
        let done = Command::new("git")
            .args(["-c", "user.name=Ana", "-c", "user.email=ana@exemplo.com"])
            .args(arguments)
            .current_dir(&home)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "Início"]);
    fs::write(home.join("Loja/Item.cs"), "class Item { }\n").unwrap();

    ui.act(Build);
    ui.wait_until("o build terminar", |ui| !ui.is_building());
    ui.act(ShowProblems);
    let [name, field, variable] = ["CS0103 Venda.cs:3", "CS0169 Item.cs:1", "CS0219 Caixa.cs:2"];
    assert_eq!(rows(&mut ui), [name, variable, field]);
    assert!(ui.shows("1 erro") && ui.shows("2 avisos") && ui.shows("0 mensagens"));

    ui.click("Ordenar por código");
    ui.click("Ordenar por código");
    assert_eq!(rows(&mut ui), [variable, field, name]);
    ui.click("Ordenar por severidade");
    ui.click("2 avisos");
    assert_eq!(rows(&mut ui), [name]);
    ui.click("2 avisos");

    choose(&mut ui, "Origem: Build + IntelliSense", "Somente IntelliSense");
    assert!(rows(&mut ui).is_empty() && ui.shows("0 erros"));
    choose(&mut ui, "Origem: Somente IntelliSense", "Build + IntelliSense");

    // A double click opens the file, which then counts for the other scopes.
    ui.double_click("CS0103 O nome 'totl' não existe, Loja/Venda.cs linha 3");
    ui.settle();
    assert!(active_text(&mut ui).starts_with("class A"));
    choose(&mut ui, "Escopo: Solução inteira", "Documento atual");
    assert_eq!(rows(&mut ui), [name]);
    assert!(ui.shows("0 avisos"));
    choose(&mut ui, "Escopo: Documento atual", "Documentos abertos");
    assert_eq!(rows(&mut ui), [name]);
    choose(&mut ui, "Escopo: Documentos abertos", "Projeto atual");
    assert_eq!(rows(&mut ui), [name, field]);
    choose(&mut ui, "Escopo: Projeto atual", "Documentos alterados");
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| workspace.update(cx, |workspace, cx| workspace.refresh(cx)));
    ui.wait_until("o Git dizer o que mudou", |ui| rows(ui) == [field]);
    choose(&mut ui, "Escopo: Documentos alterados", "Solução inteira");

    ui.with(|window, cx| {
        let panel = workspace.read(cx).editor().unwrap().read(cx).problems().clone();
        panel.update(cx, |panel, cx| panel.set_search("caixa", window, cx));
    });
    ui.settle();
    assert_eq!(rows(&mut ui), [variable]);

    // Without the server, the menu has what does not need it.
    ui.right_click("CS0219 A variável 'y' nunca é usada, Caixa/Caixa.cs linha 2");
    ui.settle();
    assert!(ui.shows("Copiar") && ui.shows("Mostrar Ajuda de Erro") && !ui.shows("Suprimir"));
    ui.click("Copiar");
    let copied = ui.with(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
    assert!(copied.starts_with("Aviso\tCS0219\tA variável 'y' nunca é usada\tCaixa\t"), "{copied}");
    assert!(copied.ends_with("Caixa.cs\t2"), "{copied}");
}

const ABERTO: &str = "\
namespace Loja;

public class Aberto
{
    private int total = 1;

    public int Total() => total;
}
";

const FECHADO: &str = "\
namespace Loja;

public class Fechado
{
    public void Somar()
    {
        int soma = 1;
    }

    public void Contar()
    {
        int conta = 2;
    }
}
";

const STYLE: &str = "root = true\n\n[*.cs]\nindent_size = 4\n\
    dotnet_diagnostic.IDE0044.severity = warning\n";

fn read(folder: &Path, name: &str) -> String {
    fs::read_to_string(folder.join(name)).unwrap()
}

fn has(ui: &mut Ui, row: &str) -> bool {
    rows(ui).iter().any(|it| it == row)
}

/// Opens the menu of the row about `code` and waits for what the server offers.
fn menu(ui: &mut Ui, code: &str, expected: &str) {
    let workspace = ui.workspace.clone();
    let label = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        let root = editor.solution().root.clone();
        let rows = editor.problems().read(cx).shown().rows.clone();
        let row = rows.iter().find(|row| row.code == code).unwrap();
        let file = row.path.strip_prefix(root).unwrap().display();
        format!("{code} {}, {file} linha {}", row.message, row.position.0 + 1)
    });
    ui.right_click(&label);
    ui.wait_until("o C# dizer o que pode fazer", |ui| ui.shows(expected));
    ui.settle();
}

#[test]
#[ignore = "usa o Roslyn"]
fn acts_on_the_errors_with_the_server() {
    let (mut ui, folder) = Ui::open_console("Console.WriteLine();\n");
    fs::write(folder.join("Aberto.cs"), ABERTO).unwrap();
    fs::write(folder.join("Fechado.cs"), FECHADO).unwrap();
    fs::write(folder.join(".editorconfig"), STYLE).unwrap();
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let explorer = workspace.read(cx).editor().unwrap().read(cx).explorer().clone();
        explorer.update(cx, |explorer, cx| explorer.reload_dir(&folder, cx));
    });
    ui.wait_until("o arquivo aparecer na árvore", |ui| ui.shows("Aberto.cs"));
    ui.double_click("Aberto.cs");
    ui.act(ShowProblems);
    ui.wait_seconds(240, "o C# ficar pronto", |ui| {
        ui.with(|_, cx| workspace.read(cx).language_status(cx) == Some(LanguageStatus::Ready))
    });
    let (field, sum, count) =
        ("IDE0044 Aberto.cs:5", "CS0219 Fechado.cs:7", "CS0219 Fechado.cs:12");
    ui.wait_until("o aviso do arquivo aberto aparecer", |ui| has(ui, field));
    assert!(!has(&mut ui, sum));

    // Files that were never opened.
    ui.act(SetLanguageOption(LanguageOption::Analysis(AnalysisScope::Solution)));
    ui.wait_until("os avisos do arquivo fechado aparecerem", |ui| has(ui, sum) && has(ui, count));
    ui.shot("441-solucao-inteira");

    // The build finds the same, and each shows once.
    ui.act(Build);
    ui.wait_seconds(120, "o build terminar", |ui| !ui.is_building());
    ui.act(ShowProblems);
    let twice = rows(&mut ui).iter().filter(|row| *row == sum).count();
    assert_eq!(twice, 1, "{:?}", rows(&mut ui));
    choose(&mut ui, "Origem: Build + IntelliSense", "Somente build");
    assert!(has(&mut ui, sum));
    choose(&mut ui, "Origem: Somente build", "Build + IntelliSense");
    ui.click("Escopo: Solução inteira");
    ui.settle();
    ui.shot("440-lista-de-erros-filtros");
    ui.press("escape");

    // Around the line, in the open file, as one undo step.
    menu(&mut ui, "IDE0044", "Suprimir");
    ui.hover("Suprimir");
    ui.settle();
    ui.shot("442-suprimir");
    ui.click("Na Origem");
    ui.wait_until("a supressão ser escrita", |ui| active_text(ui) != ABERTO);
    let text = active_text(&mut ui);
    let line = "    private int total = 1;\n";
    let (before, after) = text.split_once(line).unwrap();
    assert!(before.contains("#pragma warning disable IDE0044"), "{text}");
    assert!(after.starts_with("#pragma warning restore IDE0044"), "{text}");
    ui.wait_until("o aviso sumir", |ui| !rows(ui).iter().any(|row| row.starts_with("IDE0044")));
    ui.with(|window, cx| {
        let panel = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone();
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    });
    ui.press("ctrl-z");
    assert_eq!(active_text(&mut ui), ABERTO);
    ui.wait_until("o aviso voltar", |ui| has(ui, field));

    // In a file of their own.
    menu(&mut ui, "IDE0044", "Suprimir");
    ui.hover("Suprimir");
    ui.click("No Arquivo de Supressão");
    ui.wait_until("o arquivo ser criado", |_| folder.join("GlobalSuppressions.cs").exists());
    let suppressions = read(&folder, "GlobalSuppressions.cs");
    assert!(!suppressions.contains('\r'), "{suppressions:?}");
    assert!(
        suppressions.contains("[assembly: SuppressMessage(\"Style\", \"IDE0044"),
        "{suppressions}"
    );
    ui.wait_until("o aviso sumir", |ui| !has(ui, field));

    // Every one of the project, in a closed file, after a preview.
    menu(&mut ui, "CS0219", "Corrigir todos");
    ui.hover("Corrigir todos");
    ui.click("Projeto");
    ui.wait_until("a prévia aparecer", |ui| ui.shows("Aplicar"));
    assert_eq!(read(&folder, "Fechado.cs"), FECHADO);
    ui.click("Aplicar");
    ui.wait_until("os dois serem corrigidos", |_| {
        let text = read(&folder, "Fechado.cs");
        !text.contains("soma =") && !text.contains("conta =")
    });
    ui.act(ShowProblems);
    ui.wait_until("os avisos sumirem", |ui| !rows(ui).iter().any(|row| row.starts_with("CS0219")));

    // The severity goes to the nearest file with the rules.
    fs::write(folder.join("Fechado.cs"), FECHADO).unwrap();
    ui.wait_until("os avisos voltarem", |ui| has(ui, sum));
    menu(&mut ui, "CS0219", "Definir severidade");
    ui.hover("Definir severidade");
    ui.click("Nenhuma");
    ui.wait_until("a prévia aparecer", |ui| ui.shows("Aplicar"));
    ui.settle();
    ui.shot("443-definir-severidade");
    ui.click("Aplicar");
    let expected = format!("{STYLE}dotnet_diagnostic.CS0219.severity = none\n");
    ui.wait_until("a regra ser escrita", |_| read(&folder, ".editorconfig") == expected);
    ui.act(ShowProblems);
    ui.wait_until("os avisos sumirem", |ui| !rows(ui).iter().any(|row| row.starts_with("CS0219")));
}
