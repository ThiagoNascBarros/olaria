//! C# support with the Roslyn server and the real SDK.
//!
//! The first time, it downloads the server: `cargo test -p olaria --test csharp -- --ignored`.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf, process::Command};

use common::Ui;
use gpui_kit::{component::input, test::TestWindowExt as _};
use olaria::integrations::language::LanguageStatus;
use olaria_core::dotnet::Dotnet;

const PEDIDO: &str = "namespace Loja;\n\n/// <summary>Um pedido.</summary>\npublic class Pedido\n{\n    \
                      public decimal Total() => 1m;\n}\n";

fn open_shop() -> (Ui, PathBuf) {
    open_shop_with(&[])
}

/// Like [`open_shop`], with more files in the project before the server loads it.
fn open_shop_with(files: &[(&str, &str)]) -> (Ui, PathBuf) {
    let mut ui = Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
    let folder = ui.home.join("Loja");
    let created = Command::new("dotnet")
        .args(["new", "console", "-n", "Loja", "-o"])
        .arg(&folder)
        .output()
        .unwrap();
    assert!(created.status.success(), "{created:?}");
    fs::write(folder.join("Pedido.cs"), PEDIDO).unwrap();
    fs::write(folder.join("Program.cs"), "using Loja;\n\nvar pedido = new Pedido();\n").unwrap();
    for (name, text) in files {
        fs::write(folder.join(name), text).unwrap();
    }

    let workspace = ui.workspace.clone();
    let project = folder.join("Loja.csproj");
    ui.with(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_solution(project, window, cx));
    });
    ui.settle();
    ui.double_click("Program.cs");
    ui.wait_ready();
    (ui, folder)
}

impl Ui {
    fn wait_ready(&mut self) {
        self.wait_until("o servidor de C# ficar pronto", |ui| {
            let workspace = ui.workspace.clone();
            ui.with(|_, cx| match workspace.read(cx).language_status(cx) {
                Some(LanguageStatus::Failed(message)) => panic!("{message}"),
                status => status == Some(LanguageStatus::Ready),
            })
        });
    }

    /// Opens the quick actions at a point in the file and returns their titles.
    fn open_quick_actions(&mut self, file: &std::path::Path, position: (u32, u32)) -> Vec<String> {
        let workspace = self.workspace.clone();
        let editor = self.with(|window, cx| {
            let view = workspace.read(cx).editor().unwrap().clone();
            let panel = view.read(cx).find(file, cx).unwrap();
            view.update(cx, |view, cx| view.activate(&panel, window, cx));
            panel.update(cx, |panel, cx| panel.go_to(position, window, cx));
            panel.read(cx).editor().clone()
        });
        self.settle();
        for _ in 0..20 {
            self.with(|window, cx| window.dispatch_action(Box::new(input::ToggleCodeActions), cx));
            for _ in 0..4 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                self.settle();
            }
            let titles: Vec<_> = self.with(|_, cx| {
                let menu = editor.read(cx).code_action_menu_state();
                let items = menu.items.iter().filter(|_| menu.open);
                items.map(|item| item.action.title.clone()).collect()
            });
            if !titles.is_empty() {
                return titles;
            }
        }
        Vec::new()
    }

    fn text_of(&mut self, file: &std::path::Path) -> String {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.find(file, cx).unwrap().read(cx).text(cx).to_string()
        })
    }

    fn restore(&mut self, file: &std::path::Path, text: &str) {
        let workspace = self.workspace.clone();
        self.with(|window, cx| {
            let panel = workspace.read(cx).editor().unwrap().read(cx).find(file, cx).unwrap();
            panel.update(cx, |panel, cx| panel.restore_unsaved(text.into(), window, cx));
        });
        self.settle();
    }

    fn text_and_cursor(&mut self) -> (String, (u32, u32)) {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let active = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().read(cx);
            (active.text(cx).to_string(), active.cursor(cx))
        })
    }

    fn has_completions(&mut self) -> bool {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let active = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().read(cx);
            active.editor().read(cx).completion_menu_state().open
        })
    }
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn completes_diagnoses_navigates_and_renames() {
    let (mut ui, folder) = open_shop();

    ui.press("ctrl-end");
    ui.type_text("pedido.To");
    ui.wait_until("as sugestões abrirem", Ui::has_completions);
    ui.settle();
    ui.shot("20-sugestoes");
    ui.press("enter");
    let (text, _) = ui.text_and_cursor();
    assert!(text.ends_with("pedido.Total"), "{text}");

    ui.wait_until("o erro de sintaxe aparecer", |ui| ui.errors().contains(&"CS1002".to_owned()));
    ui.with(|window, cx| window.dispatch_action(Box::new(olaria::actions::ShowProblems), cx));
    ui.settle();
    ui.shot("21-erros");
    ui.type_text("();");
    ui.wait_until("o erro sumir", |ui| ui.errors().is_empty());

    // Definition: from the usage in Program.cs to the declaration in Pedido.cs.
    ui.with(|window, cx| window.dispatch_action(Box::new(input::GoToDefinition), cx));
    ui.press("left");
    ui.press("left");
    ui.press("left");
    ui.with(|window, cx| window.dispatch_action(Box::new(input::GoToDefinition), cx));
    ui.wait_until("abrir a definição", |ui| ui.text_and_cursor().0 == PEDIDO);
    assert_eq!(ui.text_and_cursor().1, (6, 20));

    // Rename: changes both open files.
    ui.press("f2");
    ui.shot("22-renomear");
    ui.with(|window, cx| window.input("Soma", cx));
    ui.press("enter");
    ui.wait_until("renomear", |ui| ui.text_and_cursor().0.contains("decimal Soma()"));
    ui.press("ctrl-shift-s");
    ui.wait_until("salvar os dois", |_| {
        fs::read_to_string(folder.join("Program.cs")).unwrap().contains("pedido.Soma();")
    });

    ui.press("shift-f12");
    ui.wait_until("listar as referências", |ui| {
        ui.shows("Linha 3: pedido.Soma();") || ui.shows("Linha 4: pedido.Soma();")
    });
    ui.shot("23-referencias");
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn quick_action_changes_the_code() {
    let (mut ui, _) = open_shop();
    // On the `var`, the server offers to replace it with the type.
    ui.press("ctrl-end");
    ui.press("up");
    ui.press("home");
    ui.press("right");
    let workspace = ui.workspace.clone();
    ui.wait_until("as ações aparecerem", |ui| {
        ui.with(|window, cx| window.dispatch_action(Box::new(input::ToggleCodeActions), cx));
        ui.settle();
        ui.with(|_, cx| {
            let active = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().read(cx);
            active.editor().read(cx).code_action_menu_state().open
        })
    });
    ui.shot("24-acoes-rapidas");
    let (before, _) = ui.text_and_cursor();
    ui.press("enter");
    ui.wait_until("a ação mudar o código", |ui| ui.text_and_cursor().0 != before);
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn every_offered_quick_action_changes_the_code() {
    let (mut ui, folder) = open_shop();
    let code = "namespace Loja;\n\npublic class Cliente\n{\n    public string Nome = \"\";\n    \
                public int Soma(int a)\n    {\n        var dobro = a * 2;\n        if (dobro > 1) \
                return dobro;\n        return Outro(a);\n    }\n}\n\npublic class Vizinho { }\n";
    fs::write(folder.join("Cliente.cs"), code).unwrap();
    let file = folder.join("Cliente.cs");
    let workspace = ui.workspace.clone();
    ui.with(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_solution(folder.join("Loja.csproj"), window, cx)
        });
    });
    ui.settle();
    ui.double_click("Cliente.cs");
    ui.wait_ready();
    let mut tried = Vec::new();
    // Class, field, method, variable, condition, nonexistent name and the second class.
    for (line, column) in [(2, 15), (4, 19), (5, 16), (7, 10), (8, 9), (9, 17), (13, 15)] {
        for index in 0..40 {
            let titles = ui.open_quick_actions(&file, (line, column));
            let Some(title) = titles.get(index) else { break };
            tried.push(title.clone());
            for _ in 0..index {
                ui.press("down");
            }
            ui.press("enter");
            ui.wait_until(title, |ui| ui.text_of(&file) != code);
            ui.restore(&file, code);
        }
    }
    // Titles come in the SDK's language.
    let is_fix_all =
        |title: &String| title.starts_with("Corrigir Tudo") || title.starts_with("Fix All");
    assert!(tried.iter().any(is_fix_all), "{tried:?}");
    let moved = fs::read_to_string(folder.join("Vizinho.cs")).unwrap();
    assert!(moved.contains("public class Vizinho"), "{moved}");
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn renaming_the_file_renames_the_type_and_its_references() {
    let (mut ui, folder) = open_shop();
    ui.click("Pedido.cs");
    ui.press("f2");
    ui.type_text("Encomenda");
    ui.press("enter");
    ui.wait_until("perguntar sobre o tipo", |ui| ui.shows("Sim"));
    ui.shot("96-renomear-tipo");
    ui.click("Sim");
    let workspace = ui.workspace.clone();
    let text_of = move |ui: &mut Ui, path: PathBuf| {
        let workspace = workspace.clone();
        ui.with(move |_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            match editor.find(&path, cx) {
                Some(panel) => panel.read(cx).text(cx).to_string(),
                None => fs::read_to_string(&path).unwrap_or_default(),
            }
        })
    };
    let (program, renamed) = (folder.join("Program.cs"), folder.join("Encomenda.cs"));
    ui.wait_until("trocar a referência", |ui| {
        text_of(ui, program.clone()).contains("new Encomenda()")
    });
    assert!(renamed.is_file());
    assert!(!folder.join("Pedido.cs").exists());
    assert!(text_of(&mut ui, renamed).contains("class Encomenda"));
    ui.shot("97-tipo-renomeado");
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn references_tell_reads_from_writes() {
    let (mut ui, folder) = open_shop();
    let order = folder.join("Pedido.cs");
    ui.double_click("Pedido.cs");
    let text = "namespace Loja;\n\npublic class Pedido\n{\n    private decimal total;\n\n    \
                public void Somar(decimal item)\n    {\n        total = total + item;\n    }\n}\n";
    ui.restore(&order, text);
    let workspace = ui.workspace.clone();
    // On the declaration: three places, of which the assignment is a write.
    ui.with(|window, cx| {
        let panel = workspace.read(cx).editor().unwrap().read(cx).find(&order, cx).unwrap();
        panel.update(cx, |panel, cx| panel.go_to((4, 22), window, cx));
    });
    ui.wait_until("o Roslyn realçar as referências", |ui| {
        let workspace = ui.workspace.clone();
        ui.with(|_, cx| {
            let panel = workspace.read(cx).editor().unwrap().read(cx).find(&order, cx).unwrap();
            let references = panel.read(cx).references().to_vec();
            references.len() == 3
                && references.iter().any(|r| r.write)
                && references.iter().any(|r| !r.write)
        })
    });
    ui.shot("286-referencias-escrita");
}

/// Edit › Advanced reaches the language server: commenting out a broken line clears the error.
#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn commenting_a_broken_line_clears_its_error() {
    let (mut ui, _) = open_shop();
    // Compiler errors; with the line commented, only a style suggestion (IDE0059) remains.
    let has_error = |ui: &mut Ui| ui.errors().iter().any(|code| code.starts_with("CS"));
    ui.press("ctrl-end");
    ui.type_text("pedido.Nada()");
    ui.wait_until("o erro aparecer", has_error);
    ui.press("ctrl-k ctrl-c");
    assert!(ui.text_and_cursor().0.ends_with("// pedido.Nada()"));
    ui.wait_until("o erro sumir", |ui| !has_error(ui));
    ui.press("ctrl-z");
    ui.wait_until("o erro voltar", has_error);
}

#[test]
#[ignore = "baixa e usa o servidor Roslyn"]
fn go_to_all_lists_types_and_members() {
    let servico = "namespace Loja.Servicos;\n\npublic class PedidoServico\n{\n    \
                   public decimal ProcessarSaldo() => 0m;\n    public int Parcelas { get; set; }\n}\n";
    let (mut ui, _) = open_shop_with(&[("PedidoServico.cs", servico)]);
    ui.double_click("PedidoServico.cs");
    ui.wait_ready();

    ui.press("ctrl-t");
    ui.with(|window, cx| window.input("t:PS", cx));
    ui.wait_until("o tipo PedidoServico aparecer", |ui| ui.shows("PedidoServico"));
    ui.shot("241-ir-para-tipo");
    ui.press("escape");

    ui.press("ctrl-t");
    ui.with(|window, cx| window.input("m:proc", cx));
    ui.wait_until("o método aparecer", |ui| ui.shows("ProcessarSaldo"));
    ui.press("enter");
    ui.wait_until("o arquivo do método abrir", |ui| {
        let workspace = ui.workspace.clone();
        ui.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.active().unwrap().read(cx).cursor(cx).0 == 5
        })
    });

    // "Documento atual" lists the file's own symbols, with nothing typed.
    ui.press("ctrl-t");
    ui.click("Somente o documento atual");
    ui.wait_until("as propriedades do arquivo aparecerem", |ui| ui.shows("Parcelas : int"));
    ui.shot("244-documento-atual");
}
