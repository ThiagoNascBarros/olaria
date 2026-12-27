//! Cobertura de código, listas de reprodução, configurações de execução e testes após compilar
//! (OLARIA-068).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf, process::Command};

use common::Ui;
use olaria::{
    actions::{AnalyzeCoverage, RunTests, ShowTests, ToggleRunTestsAfterBuild, UseRunSettings},
    views::editor::{CoveragePanel, OutputSource, TestsPanel},
};
use olaria_core::dotnet::{Dotnet, coverage};

const PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <TargetFramework>net10.0</TargetFramework>
    <IsTestProject>true</IsTestProject>
  </PropertyGroup>
</Project>
"#;

const TESTS: &str = r#"namespace Loja.Testes;

public class CalculadoraTestes
{
    [Fact]
    public void Soma() => Assert.Equal(3, Calculadora.Soma(1, 2));

    [Fact]
    public void Divide() => Assert.Equal(2, Calculadora.Divide(4, 2));
}
"#;

const CODE: &str = r#"namespace Loja;

public static class Calculadora
{
    public static int Soma(int a, int b)
    {
        return a + b;
    }

    public static int Divide(int a, int b)
    {
        if (b == 0)
        {
            throw new DivideByZeroException();
        }
        return a / b;
    }
}
"#;

fn report(folder: &std::path::Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<coverage line-rate="0.8" version="1.9">
  <sources><source>{}/</source></sources>
  <packages><package name="Loja"><classes>
    <class name="Loja.Calculadora" filename="Calculadora.cs" line-rate="0.8">
      <methods>
        <method name="Soma" signature="(System.Int32,System.Int32)"><lines>
          <line number="6" hits="1" branch="False" /><line number="7" hits="1" branch="False" /><line number="8" hits="1" branch="False" />
        </lines></method>
        <method name="Divide" signature="(System.Int32,System.Int32)"><lines>
          <line number="11" hits="1" branch="False" />
          <line number="12" hits="1" branch="True" condition-coverage="50% (1/2)" />
          <line number="13" hits="0" branch="False" /><line number="14" hits="0" branch="False" /><line number="15" hits="0" branch="False" />
          <line number="16" hits="1" branch="False" /><line number="17" hits="1" branch="False" />
        </lines></method>
      </methods>
      <lines>
        <line number="6" hits="1" branch="False" /><line number="7" hits="1" branch="False" /><line number="8" hits="1" branch="False" />
        <line number="11" hits="1" branch="False" />
        <line number="12" hits="1" branch="True" condition-coverage="50% (1/2)" />
        <line number="13" hits="0" branch="False" /><line number="14" hits="0" branch="False" /><line number="15" hits="0" branch="False" />
        <line number="16" hits="1" branch="False" /><line number="17" hits="1" branch="False" />
      </lines>
    </class>
  </classes></package></packages>
</coverage>"#,
        folder.display()
    )
}

impl Ui {
    fn explorer<R>(&mut self, read: impl FnOnce(&TestsPanel) -> R) -> R {
        self.read_editor(|editor, cx| read(editor.tests().read(cx)))
    }

    fn coverage_panel<R>(&mut self, read: impl FnOnce(&CoveragePanel) -> R) -> Option<R> {
        self.read_editor(|editor, cx| editor.coverage_panel().map(|panel| read(panel.read(cx))))
    }

    fn colored_lines(&mut self) -> usize {
        self.read_editor(|editor, cx| {
            editor.active().map_or(0, |panel| panel.read(cx).covered_lines(cx))
        })
    }
}

fn open() -> (Ui, PathBuf) {
    let mut ui = Ui::new();
    let folder = ui.home.join("Loja.Testes");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("Loja.Testes.csproj"), PROJECT).unwrap();
    fs::write(folder.join("CalculadoraTestes.cs"), TESTS).unwrap();
    fs::write(folder.join("Calculadora.cs"), CODE).unwrap();
    ui.open_solution(folder.join("Loja.Testes.csproj"));
    ui.act(ShowTests);
    ui.wait_until("os testes aparecerem", |ui| ui.explorer(|it| it.tests().len()) == 2);
    (ui, folder)
}

#[test]
fn coverage_results_color_the_code() {
    let (mut ui, folder) = open();
    let read = coverage::read_cobertura(&report(&folder)).unwrap();
    let workspace = ui.workspace.clone();
    ui.with(|window, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |editor, cx| editor.show_coverage(read, window, cx));
    });
    ui.settle();
    assert_eq!(
        ui.coverage_panel(CoveragePanel::shown_rows).unwrap(),
        [
            "Loja.dll 70,00%",
            "  Loja.Calculadora 70,00%",
            "    Soma() 100,00%",
            "    Divide() 57,14%"
        ]
    );
    // A method opens on its first line; the file comes colored.
    ui.double_click("Divide(): 57,14%");
    ui.wait_until("o arquivo abrir colorido", |ui| ui.colored_lines() == 10);
    ui.shot("640-cobertura-de-codigo");

    ui.click("Mostrar coloração da cobertura de código");
    assert_eq!(ui.colored_lines(), 0);
    ui.click("Mostrar coloração da cobertura de código");
    assert_eq!(ui.colored_lines(), 10);
}

#[test]
fn playlists_show_only_their_tests() {
    let (mut ui, folder) = open();
    ui.click("Soma: não executado");
    ui.click("Lista de reprodução");
    ui.click("Nova lista de reprodução com o selecionado");
    let file = folder.join("Playlist1.playlist");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "<Playlist Version=\"1.0\"><Add Test=\"Loja.Testes.CalculadoraTestes.Soma\" /></Playlist>"
    );
    assert_eq!(ui.explorer(|it| it.playlist().map(PathBuf::from)), Some(file.clone()));
    assert_eq!(ui.explorer(TestsPanel::shown_rows).last().unwrap(), "      Soma");
    assert_eq!(ui.explorer(TestsPanel::shown_rows).len(), 4);
    ui.shot("641-lista-de-reproducao");

    ui.click("Mostrar todos os testes");
    assert_eq!(ui.explorer(TestsPanel::shown_rows).len(), 5);

    // Testar › Abrir lista de reprodução shows it again.
    ui.click("Testar");
    ui.hover("Abrir lista de reprodução");
    ui.shot("642-menu-testar");
    ui.click("Playlist1.playlist");
    assert_eq!(ui.explorer(TestsPanel::shown_rows).len(), 4);
}

#[test]
fn run_settings_and_tests_after_build_go_to_dotnet_test() {
    let (mut ui, folder) = open();
    fs::write(folder.join("Loja.runsettings"), "<RunSettings />").unwrap();
    ui.act(ShowTests);
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| workspace.update(cx, |workspace, cx| workspace.refresh(cx)));
    ui.wait_until("o arquivo aparecer", |ui| ui.explorer(|it| it.run_settings().len()) == 1);
    ui.act(UseRunSettings(Some(folder.join("Loja.runsettings"))));
    ui.act(RunTests);
    ui.wait_until("a execução terminar", |ui| {
        ui.read_editor(|editor, cx| editor.output().read(cx).text_of(OutputSource::Tests))
            .contains("--settings")
    });
    let output = ui.read_editor(|editor, cx| editor.output().read(cx).text_of(OutputSource::Tests));
    assert!(output.contains("Loja.runsettings"), "{output}");

    ui.act(ToggleRunTestsAfterBuild);
    let settings = fs::read_to_string(ui.home.join("../config/settings.json")).unwrap_or_default();
    assert!(settings.contains("\"run_after_build\": true"), "{settings}");
    assert!(settings.contains("Loja.runsettings"), "{settings}");
}

#[test]
#[ignore = "usa o SDK do .NET e o nuget.org"]
fn analyzes_coverage_with_the_sdk() {
    let mut ui = Ui::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
    let root = ui.home.join("Loja");
    let run = |args: &[&str]| {
        let done = Command::new("dotnet").args(args).current_dir(&root).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    fs::create_dir_all(&root).unwrap();
    run(&["new", "classlib", "-o", "Loja", "-n", "Loja"]);
    run(&["new", "xunit", "-o", "Loja.Testes", "-n", "Loja.Testes"]);
    run(&["add", "Loja.Testes", "reference", "Loja"]);
    fs::remove_file(root.join("Loja/Class1.cs")).unwrap();
    fs::remove_file(root.join("Loja.Testes/UnitTest1.cs")).unwrap();
    fs::write(root.join("Loja/Calculadora.cs"), CODE).unwrap();
    fs::write(root.join("Loja.Testes/CalculadoraTestes.cs"), TESTS).unwrap();
    run(&["new", "sln", "-n", "Loja"]);
    run(&["sln", "add", "Loja/Loja.csproj", "Loja.Testes/Loja.Testes.csproj"]);
    let solution = fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|it| it.path())
        .find(|it| it.extension().is_some_and(|ext| ext == "sln" || ext == "slnx"))
        .unwrap();
    ui.open_solution(solution);
    ui.act(ShowTests);
    ui.wait_until("os testes aparecerem", |ui| ui.explorer(|it| it.tests().len()) == 2);
    ui.act(AnalyzeCoverage);
    ui.wait_until("a cobertura aparecer", |ui| {
        ui.coverage_panel(|it| it.coverage().counts().covered).unwrap_or(0) > 0
    });
    let rows = ui.coverage_panel(CoveragePanel::shown_rows).unwrap();
    assert!(rows[0].starts_with("Loja.dll"), "{rows:?}");
    assert!(rows.iter().any(|row| row.contains("Divide()")), "{rows:?}");
    ui.shot("643-cobertura-com-o-sdk");
}
