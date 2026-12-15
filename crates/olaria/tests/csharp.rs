//! Suporte a C# com o servidor Roslyn e o SDK de verdade.
//!
//! Na primeira vez baixa o servidor: `cargo test -p olaria --test csharp -- --ignored`.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf, process::Command};

use common::Ui;
use gpui_kit::{component::input, test::TestWindowExt as _};
use olaria::language::LanguageStatus;
use olaria_core::dotnet::Dotnet;

const PEDIDO: &str = "namespace Loja;\n\n/// <summary>Um pedido.</summary>\npublic class Pedido\n{\n    \
                      public decimal Total() => 1m;\n}\n";

fn open_shop() -> (Ui, PathBuf) {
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

    let workspace = ui.workspace.clone();
    let project = folder.join("Loja.csproj");
    ui.with(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_solution(project, window, cx));
    });
    ui.settle();
    ui.double_click("Program.cs");
    ui.wait_until("o servidor de C# ficar pronto", |ui| {
        let workspace = ui.workspace.clone();
        ui.with(|_, cx| match workspace.read(cx).language_status(cx) {
            Some(LanguageStatus::Failed(message)) => panic!("{message}"),
            status => status == Some(LanguageStatus::Ready),
        })
    });
    (ui, folder)
}

impl Ui {
    fn type_text(&mut self, text: &str) {
        for letter in text.chars() {
            self.with(|window, cx| window.input(&letter.to_string(), cx));
        }
    }

    fn text_and_cursor(&mut self) -> (String, (u32, u32)) {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let active = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().read(cx);
            (active.text(cx).to_string(), active.cursor(cx))
        })
    }

    fn errors(&mut self) -> Vec<String> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).problem_codes(cx))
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

    // Definição: do uso em Program.cs para a declaração em Pedido.cs.
    ui.with(|window, cx| window.dispatch_action(Box::new(input::GoToDefinition), cx));
    ui.press("left");
    ui.press("left");
    ui.press("left");
    ui.with(|window, cx| window.dispatch_action(Box::new(input::GoToDefinition), cx));
    ui.wait_until("abrir a definição", |ui| ui.text_and_cursor().0 == PEDIDO);
    assert_eq!(ui.text_and_cursor().1, (6, 20));

    // Renomear: muda os dois arquivos abertos.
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
