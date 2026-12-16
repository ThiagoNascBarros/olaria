//! Gerenciador de Testes com o SDK e o xUnit de verdade.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, process::Command};

use common::Ui;
use olaria::{actions::ShowTests, integrations::debugger::Debugger, views::editor::TestsPanel};
use olaria_core::dotnet::{Dotnet, testing::Outcome};

const TESTS: &str = "namespace Loja.Testes;

public class PedidoTestes
{
    [Fact]
    public void Soma_os_itens()
    {
        var total = 10 + 5;
        Assert.Equal(15, total);
    }

    [Theory]
    [InlineData(1)]
    [InlineData(2)]
    public void Aceita_quantidade(int quantidade) => Assert.True(quantidade > 1);
}
";

impl Ui {
    fn tests<R>(&mut self, read: impl FnOnce(&TestsPanel) -> R) -> R {
        let workspace = self.workspace.clone();
        self.with(|_, cx| read(workspace.read(cx).editor().unwrap().read(cx).tests().read(cx)))
    }

    fn debugger<R>(&mut self, read: impl FnOnce(&Debugger) -> R) -> R {
        let workspace = self.workspace.clone();
        self.with(|_, cx| read(workspace.read(cx).editor().unwrap().read(cx).debugger().read(cx)))
    }
}

#[test]
#[ignore = "usa o SDK do .NET e o nuget.org"]
fn finds_runs_and_debugs_tests() {
    let mut ui = Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
    let folder = ui.home.join("Loja.Testes");
    let created =
        Command::new("dotnet").args(["new", "xunit", "-o"]).arg(&folder).output().unwrap();
    assert!(created.status.success(), "{created:?}");
    fs::remove_file(folder.join("UnitTest1.cs")).unwrap();
    fs::write(folder.join("PedidoTestes.cs"), TESTS).unwrap();
    ui.open_solution(folder.join("Loja.Testes.csproj"));
    ui.act(ShowTests);
    assert_eq!(ui.tests(|tests| tests.tests().len()), 2);
    ui.shot("50-testes");

    ui.click("Executar tudo");
    ui.wait_until("os testes terminarem", |ui| ui.tests(TestsPanel::counts) == (1, 1, 0));
    ui.click("Aceita_quantidade: com falha");
    let results = ui.tests(TestsPanel::shown_results);
    assert_eq!(results.len(), 2);
    let failed: Vec<_> =
        results.iter().filter(|result| result.outcome == Outcome::Failed).collect();
    assert!(failed[0].name.ends_with("(quantidade: 1)"), "{failed:?}");
    assert!(failed[0].message.contains("Assert.True"));
    ui.shot("51-resultado");
    ui.click("PedidoTestes.cs, linha 15");
    ui.settle();

    // Depurar um teste para dentro dele, sem rodar os outros.
    let path = folder.join("PedidoTestes.cs");
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |editor, cx| editor.toggle_breakpoint(&path, 8, cx));
    });
    ui.click("Soma_os_itens: aprovado");
    ui.click("Depurar Soma_os_itens");
    ui.wait_until("parar no teste", |ui| {
        ui.debugger(|debugger| {
            debugger.locals().iter().any(|row| row.path == "total" && row.variable.value == "15")
        })
    });
    ui.shot("52-depurando-teste");
    ui.press("f5");
    ui.wait_until("o teste terminar", |ui| ui.tests(TestsPanel::counts) == (1, 1, 0));
    ui.wait_until("o depurador sair", |ui| !ui.debugger(Debugger::is_active));
}
