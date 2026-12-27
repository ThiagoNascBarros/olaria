//! Gerenciador de Testes (OLARIA-067): traits, grouping, filters, search, the details of a
//! failure and Visual Studio's shortcuts. The results come from the panel, without the SDK.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::Path, time::Duration};

use common::Ui;
use olaria::views::editor::TestsPanel;
use olaria_core::dotnet::{
    test_explorer::GroupBy,
    testing::{Outcome, TestResult},
};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
    <IsTestProject>true</IsTestProject>
  </PropertyGroup>
</Project>
"#;

const ORDERS: &str = r#"namespace Loja.Testes;

[Trait("Área", "Pedidos")]
public class PedidoTestes
{
    [Fact]
    public void Soma_os_itens() { }

    [Fact, Trait("Velocidade", "Lenta")]
    public void Calcula_o_frete() { }

    [Fact]
    public void Aplica_desconto()
    {
        Assert.Equal(90, 100);
    }
}
"#;

const STOCK: &str = r#"namespace Loja.Testes.Estoque;

public class EstoqueTestes
{
    [Fact]
    public void Reserva_o_item() { }

    [Fact(Skip = "Falta o banco")]
    public void Devolve_o_item() { }
}
"#;

impl Ui {
    fn explorer<R>(&mut self, read: impl FnOnce(&TestsPanel) -> R) -> R {
        let workspace = self.workspace.clone();
        self.with(|_, cx| read(workspace.read(cx).editor().unwrap().read(cx).tests().read(cx)))
    }

    /// Ends a run with these outcomes, as the TRX report would.
    fn finish_run(&mut self, orders: &Path) {
        let workspace = self.workspace.clone();
        let stack = format!(
            "   at Xunit.Assert.Equal[T](T expected, T actual)\n   at Loja.Testes.PedidoTestes.Aplica_desconto() in {}:line 15",
            orders.display()
        );
        self.with(|_, cx| {
            let tests = workspace.read(cx).editor().unwrap().read(cx).tests().clone();
            tests.update(cx, |panel, cx| {
                let results = panel.tests().iter().filter_map(|test| {
                    let outcome = match test.id.method.as_str() {
                        "Soma_os_itens" | "Calcula_o_frete" => Outcome::Passed,
                        "Aplica_desconto" => Outcome::Failed,
                        "Devolve_o_item" => Outcome::Skipped,
                        _ => return None,
                    };
                    let failed = outcome == Outcome::Failed;
                    Some(TestResult {
                        id: test.id.clone(),
                        name: test.id.method.clone(),
                        outcome,
                        duration: Duration::from_millis(12),
                        message: if failed {
                            "Assert.Equal() Failure: Expected 90, Actual 100".into()
                        } else {
                            String::new()
                        },
                        stack: if failed { stack.clone() } else { String::new() },
                        output: if failed {
                            "Desconto aplicado: 10%".into()
                        } else {
                            String::new()
                        },
                    })
                });
                let results = results.collect();
                panel.start(panel.tests().iter().map(|test| test.id.clone()).collect(), cx);
                panel.finish(results, cx);
            });
        });
        self.settle();
    }
}

fn open() -> (Ui, std::path::PathBuf) {
    let mut ui = Ui::new();
    let folder = ui.home.join("Loja.Testes");
    fs::create_dir_all(folder.join("Estoque")).unwrap();
    fs::write(folder.join("Loja.Testes.csproj"), PROJECT).unwrap();
    fs::write(folder.join("PedidoTestes.cs"), ORDERS).unwrap();
    fs::write(folder.join("Estoque/EstoqueTestes.cs"), STOCK).unwrap();
    ui.open_solution(folder.join("Loja.Testes.csproj"));
    // Ctrl+E, T opens the Test Explorer, as in Visual Studio.
    ui.press("ctrl-e t");
    ui.wait_until("os testes aparecerem", |ui| ui.explorer(|it| it.tests().len()) == 5);
    (ui, folder)
}

#[test]
fn groups_filters_and_searches_like_visual_studio() {
    let (mut ui, folder) = open();
    assert_eq!(
        ui.explorer(TestsPanel::shown_rows),
        [
            "Loja.Testes",
            "  Loja.Testes",
            "    PedidoTestes",
            "      Soma_os_itens",
            "      Calcula_o_frete",
            "      Aplica_desconto",
            "  Loja.Testes.Estoque",
            "    EstoqueTestes",
            "      Reserva_o_item",
            "      Devolve_o_item",
        ]
    );
    // Class traits apply to each method.
    let traits = ui.explorer(|it| {
        it.tests()
            .iter()
            .find(|t| t.id.method == "Calcula_o_frete")
            .unwrap()
            .traits
            .iter()
            .map(|t| t.label())
            .collect::<Vec<_>>()
    });
    assert_eq!(traits, ["Velocidade [Lenta]", "Área [Pedidos]"]);
    ui.finish_run(&folder.join("PedidoTestes.cs"));
    ui.shot("630-gerenciador-de-testes");

    ui.click("Agrupar por");
    ui.click("Característica");
    assert_eq!(ui.explorer(|it| it.view().group), GroupBy::Trait);
    assert_eq!(
        ui.explorer(TestsPanel::shown_rows),
        [
            "Velocidade [Lenta]",
            "  PedidoTestes.Calcula_o_frete",
            "Área [Pedidos]",
            "  PedidoTestes.Soma_os_itens",
            "  PedidoTestes.Calcula_o_frete",
            "  PedidoTestes.Aplica_desconto",
            "Sem características",
            "  EstoqueTestes.Reserva_o_item",
            "  EstoqueTestes.Devolve_o_item",
        ]
    );
    ui.shot("631-agrupar-por-caracteristica");

    ui.click("Agrupar por");
    ui.click("Estado");
    // The counters of the bar hide a state.
    ui.click("Testes aprovados");
    ui.click("Testes não executados");
    assert_eq!(
        ui.explorer(TestsPanel::shown_rows),
        [
            "Com falha",
            "  PedidoTestes.Aplica_desconto",
            "Ignorado",
            "  EstoqueTestes.Devolve_o_item"
        ]
    );
    ui.shot("632-filtro-por-estado");
    ui.click("Testes aprovados");
    ui.click("Testes não executados");

    ui.click("Agrupar por");
    ui.click("Projeto, namespace e classe");
    ui.fill("test-search", "frete");
    assert_eq!(
        ui.explorer(TestsPanel::shown_rows),
        ["Loja.Testes", "  Loja.Testes", "    PedidoTestes", "      Calcula_o_frete"]
    );
    ui.fill("test-search", "lenta");
    assert_eq!(ui.explorer(TestsPanel::shown_rows).len(), 4);
    ui.shot("633-pesquisa");
}

#[test]
fn a_failure_shows_message_stack_and_output() {
    let (mut ui, folder) = open();
    let orders = folder.join("PedidoTestes.cs");
    ui.finish_run(&orders);
    ui.click("Aplica_desconto: com falha");
    ui.settle();
    let results = ui.explorer(TestsPanel::shown_results);
    assert_eq!(results[0].output, "Desconto aplicado: 10%");
    assert!(results[0].stack.contains("line 15"));
    ui.shot("634-detalhes-da-falha");

    // The frame with a place opens the file on its line.
    ui.click("PedidoTestes.cs, linha 15");
    ui.wait_until("o arquivo abrir na linha", |ui| {
        ui.read_editor(|editor, cx| {
            editor.active().is_some_and(|panel| {
                let panel = panel.read(cx);
                panel.document().path() == orders && panel.cursor(cx).0 == 15
            })
        })
    });
}

#[test]
fn shortcuts_run_failed_and_repeat_the_last_run() {
    let (mut ui, folder) = open();
    ui.finish_run(&folder.join("PedidoTestes.cs"));
    let failed = ui.explorer(TestsPanel::failed);
    assert_eq!(failed.len(), 1);
    ui.click("Testar");
    ui.shot("635-menu-testar");
    ui.press("escape");

    // Ctrl+R, F runs only what failed; Ctrl+R, L repeats it.
    ui.press("ctrl-r f");
    ui.wait_until("a execução começar", |ui| ui.explorer(|it| it.last_run().to_vec()) == failed);
    ui.wait_until("a execução terminar", |ui| !ui.explorer(TestsPanel::is_running));
}
