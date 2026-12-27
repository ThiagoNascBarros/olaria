//! CodeLens (OLARIA-047) without a language server: Git, options and the place of the lines. And
//! with Roslyn: `cargo test -p olaria --test code_lens -- --ignored`.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::Path, path::PathBuf, process::Command, time::Duration};

use common::Ui;
use gpui_kit::Entity;
use olaria::{
    actions::{LanguageOption, Save, SetLanguageOption, ShowLensReferences},
    integrations::language::LanguageStatus,
    views::editor::{DocumentPanel, EditorEvent},
};
use olaria_core::{
    dotnet::{
        Dotnet,
        testing::{Outcome, TestResult},
    },
    language::lens::LensKind,
};

const SOLUTION: &str = "<Solution>\n  <Project Path=\"Loja/Loja.csproj\" />\n  \
    <Project Path=\"Loja.Testes/Loja.Testes.csproj\" />\n</Solution>\n";
const PROJECT: &str = "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup>\n    \
    <TargetFramework>net10.0</TargetFramework>\n  </PropertyGroup>\n</Project>\n";
const TESTS: &str = "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup>\n    \
    <TargetFramework>net10.0</TargetFramework>\n    <IsTestProject>true</IsTestProject>\n  \
    </PropertyGroup>\n  <ItemGroup>\n    \
    <ProjectReference Include=\"../Loja/Loja.csproj\" />\n  </ItemGroup>\n</Project>\n";
const VENDA: &str = "namespace Loja;\n\n/// <summary>Uma venda da loja.</summary>\n\
    public class Venda\n{\n    private readonly decimal _preco;\n\n    \
    public Venda(decimal preco)\n    {\n        _preco = preco;\n    }\n\n    \
    public decimal Total()\n    {\n        return _preco * 2;\n    }\n\n    \
    public decimal ComDesconto(decimal desconto)\n    {\n        \
    return Total() - desconto;\n    }\n}\n";
const CAIXA: &str = "namespace Loja;\n\npublic static class Caixa\n{\n    \
    public static decimal Fechar(Venda venda)\n    {\n        \
    var total = venda.Total();\n        return total;\n    }\n}\n";
const TESTES: &str = "using System;\nusing Loja;\n\n\
    [AttributeUsage(AttributeTargets.Method)]\npublic class FactAttribute : Attribute;\n\n\
    public class VendaTestes\n{\n    [Fact]\n    public void SomaOsItens()\n    {\n        \
    var venda = new Venda(2);\n        Console.WriteLine(venda.Total());\n    }\n\n    \
    [Fact]\n    public void AplicaDesconto()\n    {\n        \
    Console.WriteLine(new Venda(4).ComDesconto(1));\n    }\n}\n";

fn git(folder: &Path, arguments: &[&str]) {
    let output = Command::new("git").current_dir(folder).args(arguments).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

fn commit(folder: &Path, author: &str, days: i64, message: &str) {
    git(folder, &["add", "--all"]);
    let date = jiff::Timestamp::now() - Duration::from_secs(days as u64 * 24 * 3600 + 60);
    let author = format!("{author} <{author}@example.com>");
    let date = date.to_string();
    git(folder, &["commit", "-q", "-m", message, "--author", &author, "--date", &date]);
}

/// Two commits: Ana wrote it all and Bia changed `Total`.
fn write_solution(root: &Path) {
    for (file, text) in [
        ("Loja.slnx", SOLUTION),
        (".gitignore", "bin/\nobj/\n"),
        ("Loja/Loja.csproj", PROJECT),
        ("Loja/Venda.cs", &VENDA.replace("_preco * 2", "_preco")),
        ("Loja/Caixa.cs", CAIXA),
        ("Loja.Testes/Loja.Testes.csproj", TESTS),
        ("Loja.Testes/VendaTestes.cs", TESTES),
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Ana"]);
    git(root, &["config", "user.email", "ana@example.com"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    commit(root, "Ana", 40, "Primeira versão da loja");
    fs::write(root.join("Loja/Venda.cs"), VENDA).unwrap();
    commit(root, "Bia", 3, "Corrige o total da venda");
}

impl Ui {
    fn panel(&mut self) -> Entity<DocumentPanel> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone())
    }

    /// What is said above a member; the first with this name.
    fn lens(&mut self, member: &str) -> Vec<String> {
        let panel = self.panel();
        let texts = self.with(|_, cx| panel.read(cx).lens_texts(cx));
        texts.into_iter().find(|(name, _)| name == member).map(|(_, said)| said).unwrap_or_default()
    }

    fn members(&mut self) -> usize {
        let panel = self.panel();
        self.with(|_, cx| panel.read(cx).lens_texts(cx).len())
    }

    fn toggle(&mut self, kind: LensKind) {
        self.act(SetLanguageOption(LanguageOption::Lens(kind)));
        self.settle();
    }

    fn go_to(&mut self, line: u32, column: u32) {
        let panel = self.panel();
        self.with(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.go_to((line, column), window, cx);
                panel.focus(window, cx);
            });
        });
        self.settle();
    }

    fn open_venda(&mut self, root: &Path) -> PathBuf {
        self.open_solution(root.join("Loja.slnx"));
        let file = root.join("Loja/Venda.cs");
        let (workspace, path) = (self.workspace.clone(), file.clone());
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor.update(cx, |_, cx| cx.emit(EditorEvent::OpenFile(path)));
        });
        self.settle();
        file
    }
}

#[test]
fn git_says_who_changed_each_member() {
    let mut ui = Ui::new();
    let root = ui.home.join("Loja");
    write_solution(&root);
    ui.open_venda(&root);
    ui.wait_until("o autor aparecer", |ui| ui.lens("Total").len() == 3);
    assert_eq!(ui.lens("Total"), ["- referências", "Bia, há 3 dias", "2 alterações"]);
    assert_eq!(ui.lens("ComDesconto"), ["- referências", "Ana, há 1 mês", "1 alteração"]);
    ui.settle();
    assert!(ui.shows("Total: 2 alterações"));

    // The balloon has the commits and each one opens what it changed.
    ui.click("Total: Bia, há 3 dias");
    ui.settle();
    assert!(ui.shows("CodeLens: 2 alterações"));
    assert!(ui.shows("Commit de Ana: Primeira versão da loja"));
    ui.press("escape");
    ui.settle();
    assert!(!ui.shows("CodeLens: 2 alterações"));
    ui.click("Total: 2 alterações");
    ui.settle();
    ui.click("Commit de Bia: Corrige o total da venda");
    ui.wait_until("a diferença abrir", |ui| {
        let workspace = ui.workspace.clone();
        ui.with(|_, cx| workspace.read(cx).editor().unwrap().read(cx).diff().is_some())
    });
}

#[test]
fn a_changed_line_is_yours_until_the_commit() {
    let mut ui = Ui::new();
    let root = ui.home.join("Loja");
    write_solution(&root);
    ui.open_venda(&root);
    ui.wait_until("o autor aparecer", |ui| ui.lens("Total").len() == 3);
    ui.go_to(14, 8);
    ui.type_text("// dobro\n        ");
    ui.wait_until("a linha ser do usuário", |ui| {
        ui.lens("Total").get(1).is_some_and(|it| it == "Você, não confirmado")
    });
    // Only of the member that changed.
    assert_eq!(ui.lens("ComDesconto")[1], "Ana, há 1 mês");
    ui.act(Save);
    ui.settle();
    commit(&root, "Caio", 0, "Comenta o dobro");
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| workspace.update(cx, |workspace, cx| workspace.refresh(cx)));
    ui.wait_until("o commit aparecer", |ui| ui.lens("Total")[1].starts_with("Caio, há 1 minuto"));
    assert_eq!(ui.lens("Total")[2], "3 alterações");
}

#[test]
fn each_indicator_can_be_turned_off() {
    let mut ui = Ui::new();
    let root = ui.home.join("Loja");
    write_solution(&root);
    ui.open_venda(&root);
    ui.wait_until("o autor aparecer", |ui| ui.lens("Total").len() == 3);
    ui.toggle(LensKind::Author);
    assert_eq!(ui.lens("Total"), ["- referências", "2 alterações"]);
    ui.toggle(LensKind::References);
    assert_eq!(ui.lens("Total"), ["2 alterações"]);
    assert_eq!(ui.members(), 4);
    ui.toggle(LensKind::Enabled);
    assert_eq!(ui.members(), 0);
    assert!(!ui.shows("Total: 2 alterações"));
    ui.toggle(LensKind::Enabled);
    ui.wait_until("as linhas voltarem", |ui| ui.lens("Total") == ["2 alterações"]);
}

#[test]
fn the_lines_follow_the_members_while_typing() {
    let mut ui = Ui::new();
    let root = ui.home.join("Loja");
    write_solution(&root);
    ui.open_venda(&root);
    assert_eq!(ui.members(), 4);
    ui.go_to(11, 0);
    ui.type_text("\n    public void Novo() { }\n");
    ui.wait_until("o membro novo ter uma linha", |ui| ui.members() == 5);
    assert_eq!(ui.lens("Novo")[0], "- referências");
}

#[test]
fn the_other_half_of_a_divided_tab_starts_at_the_same_code() {
    let mut ui = Ui::new();
    let root = ui.home.join("Loja");
    write_solution(&root);
    let methods = |count: usize| -> String {
        (0..count).map(|it| format!("    void M{it}()\n    {{\n    }}\n")).collect()
    };
    fs::write(root.join("Loja/Venda.cs"), format!("class Venda\n{{\n{}}}\n", methods(60))).unwrap();
    ui.open_venda(&root);
    assert_eq!(ui.members(), 61);
    let panel = ui.panel();
    // The line of `M20` at the top, after 21 rows of the members before it and its own.
    ui.with(|_, cx| {
        let editor = panel.read(cx).editor().clone();
        let height = f64::from(f32::from(editor.read(cx).line_height().unwrap()));
        editor.update(cx, |editor, cx| editor.set_scroll_y_f64(-height * 84.0, cx));
    });
    ui.settle();
    let scroll = ui.with(|_, cx| {
        let editor = panel.read(cx).editor().read(cx);
        let map = editor.display_map();
        assert_eq!(map.display_row_to_buffer_line(84), 62);
        panel.read(cx).scroll_of_code(cx).y / editor.line_height().unwrap()
    });
    assert_eq!(scroll.round(), -62.0);
    // The class stays at the top, and only it: `M20` is still to come.
    assert!(ui.shows("Rolagem fixa: linha 1") && !ui.shows("Rolagem fixa: linha 60"));
}

#[test]
#[ignore = "instala e usa o servidor de C#"]
fn counts_references_and_tests_with_the_server() {
    let mut ui = Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
    let root = ui.home.join("Loja");
    write_solution(&root);
    let restored = Command::new("dotnet").arg("restore").current_dir(&root).output().unwrap();
    assert!(restored.status.success(), "{restored:?}");
    let venda = ui.open_venda(&root);
    let workspace = ui.workspace.clone();
    ui.wait_seconds(240, "o C# ficar pronto", |ui| {
        ui.with(|_, cx| workspace.read(cx).language_status(cx) == Some(LanguageStatus::Ready))
    });
    ui.wait_seconds(60, "as referências", |ui| ui.lens("Total")[0] == "3 referências");
    ui.wait_until("os testes", |ui| ui.lens("Total").get(1).is_some_and(|it| it == "0/1"));
    assert_eq!(ui.lens("Venda")[0], "3 referências");

    // What the last run said about the tests.
    let tests = ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().read(cx);
        editor.tests().clone()
    });
    ui.with(|_, cx| {
        tests.update(cx, |panel, cx| {
            let outcome = |method: &str| match method {
                "SomaOsItens" => Outcome::Passed,
                _ => Outcome::Failed,
            };
            let results = panel.tests().iter().map(|test| TestResult {
                id: test.id.clone(),
                name: test.id.method.clone(),
                outcome: outcome(&test.id.method),
                duration: Duration::from_millis(3),
                message: String::new(),
                stack: String::new(),
                output: String::new(),
            });
            let results = results.collect();
            panel.finish(results, cx);
        });
    });
    ui.wait_until("o resultado aparecer", |ui| ui.lens("Total")[1] == "1/1");
    ui.wait_until("o outro resultado", |ui| ui.lens("ComDesconto")[1] == "0/1");
    ui.settle();
    ui.shot("460-codelens");

    ui.click("Total: 1/1 testes passando");
    ui.settle();
    assert!(ui.shows("CodeLens: 1/1 passando") && ui.shows("Teste SomaOsItens"));
    ui.press("escape");

    // The references, from the member at the cursor.
    ui.go_to(14, 10);
    ui.act(ShowLensReferences);
    ui.wait_until("o balão", |ui| ui.shows("CodeLens: 3 referências"));
    let used = "Caixa.cs, linha 7: var total = venda.Total();";
    assert!(ui.shows(used));
    ui.shot("461-codelens-referencias");
    ui.press("escape");
    ui.settle();
    ui.click("Total: Bia, há 3 dias");
    ui.settle();
    ui.shot("462-codelens-autor");
    ui.press("escape");
    ui.settle();

    // One more call, in this file.
    ui.go_to(13, 5);
    ui.type_text("\n        Total();");
    ui.wait_seconds(30, "a contagem mudar", |ui| ui.lens("Total")[0] == "4 referências");
    ui.press("ctrl-z");
    ui.wait_seconds(30, "a contagem voltar", |ui| ui.lens("Total")[0] == "3 referências");

    // `Alt+2` and `Enter` go to the first reference.
    ui.go_to(14, 10);
    ui.press("alt-2");
    ui.wait_until("o balão", |ui| ui.shows(used));
    ui.press("enter");
    ui.wait_until("a referência abrir", |ui| {
        let panel = ui.panel();
        ui.with(|_, cx| panel.read(cx).document().path() != venda)
    });
}
