//! Compilar menu: only the project, cancel, verbosity, binary log and the "Saída" sources
//! (OLARIA-064).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::fs;

use common::Ui;
use olaria::{
    actions::{BuildProject, CancelBuild, SetBuildVerbosity, ToggleBinaryLog, ToggleOutput},
    views::editor::OutputSource,
};
use olaria_core::dotnet::commands::Verbosity;

impl Ui {
    fn create_project(&mut self) {
        self.start_new_project();
        self.fill("name", "Loja.Cli");
        self.fill("solution", "Loja");
        self.finish_new_project();
    }

    fn output_of(&mut self, source: OutputSource) -> String {
        self.read_editor(|editor, cx| editor.output().read(cx).text_of(source))
    }

    fn shown_output(&mut self) -> OutputSource {
        self.read_editor(|editor, cx| editor.output().read(cx).shown())
    }

    /// Arguments of the fake `dotnet build` running now.
    fn build_arguments(&mut self) -> Vec<String> {
        self.wait_until("a compilação começar", |ui| ui.build_process().is_some());
        let cmdline = fs::read(self.build_process().unwrap().join("cmdline")).unwrap();
        let parts = cmdline.split(|byte| *byte == 0).map(|part| String::from_utf8_lossy(part));
        parts.map(|part| part.into_owned()).collect()
    }
}

#[test]
fn builds_the_project_with_the_chosen_verbosity_and_cancels() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.click("Compilar");
    assert!(ui.shows("Compilar Loja.Cli"));
    ui.shot("600-menu-compilacao");
    ui.press("escape");

    ui.act(SetBuildVerbosity(Verbosity::Detailed));
    ui.act(ToggleBinaryLog);
    ui.act(BuildProject);
    let arguments = ui.build_arguments();
    assert!(arguments.iter().any(|it| it.ends_with("Loja.Cli.csproj")), "{arguments:?}");
    assert!(arguments.windows(2).any(|pair| pair == ["-v", "detailed"]), "{arguments:?}");
    let log = arguments.iter().find_map(|it| it.strip_prefix("-bl:")).unwrap().to_owned();
    assert!(log.contains("/obj/olaria/Loja.Cli-"), "{log}");
    assert_eq!(ui.shown_output(), OutputSource::Build);

    ui.act(CancelBuild);
    ui.wait_until("o dotnet ser encerrado", |ui| ui.build_process().is_none());
    ui.wait_until("o fim da compilação", |ui| !ui.is_building());
    let build = ui.output_of(OutputSource::Build);
    assert!(build.contains("Compilação cancelada."), "{build}");
    assert!(build.contains("0 com êxito, 0 com falha, 1 ignorado"), "{build}");
    assert!(build.contains("Log binário gravado em"), "{build}");
    ui.shot("601-compilacao-cancelada");

    // The choices stay for the next time.
    let settings = fs::read_to_string(ui.home.join("../config/settings.json")).unwrap_or_default();
    assert!(settings.contains("\"detailed\""), "{settings}");
}

#[test]
fn each_source_keeps_its_own_lines() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.act(ToggleOutput);
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        let output = editor.read(cx).output().clone();
        output.update(cx, |output, cx| {
            output.push(OutputSource::Git, "Git: branch main enviada.", cx);
            output.push(OutputSource::Build, "Programa.cs(3,5): error CS1002: ; esperado", cx);
        });
    });
    ui.act(BuildProject);
    ui.wait_until("a compilação começar", |ui| ui.build_process().is_some());
    ui.act(CancelBuild);
    ui.wait_until("o fim da compilação", |ui| !ui.is_building());
    // A new build empties only its own source.
    assert!(!ui.output_of(OutputSource::Build).contains("CS1002"));
    assert_eq!(ui.output_of(OutputSource::Git), "Git: branch main enviada.");

    ui.click("Mostrar saída de");
    ui.shot("602-saida-por-origem");
    ui.click("Controle do Código-Fonte - Git");
    assert_eq!(ui.shown_output(), OutputSource::Git);
}

#[test]
#[ignore = "usa o SDK do .NET"]
fn summary_and_errors_of_a_real_build() {
    let (mut ui, folder) = Ui::open_console("Console.WriteLine(\"oi\")\n");
    ui.act(BuildProject);
    ui.wait_until("o erro da compilação", |ui| ui.errors().contains(&"CS1002".to_owned()));
    ui.wait_until("o fim da compilação", |ui| !ui.is_building());
    let build = ui.output_of(OutputSource::Build);
    assert!(build.contains("========== Compilação: 0 com êxito, 1 com falha"), "{build}");
    assert!(build.contains("Compilação concluída às"), "{build}");

    // Double-clicking the error goes to its line.
    let line = build.lines().position(|line| line.contains("error CS1002")).unwrap();
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        let output = editor.read(cx).output().clone();
        output.update(cx, |output, cx| output.open_line(line, cx));
    });
    ui.settle();
    ui.with(|window, cx| {
        let editor = workspace.read(cx).editor().unwrap().clone();
        editor.update(cx, |editor, cx| editor.show_output(window, cx));
    });
    let cursor = ui.read_editor(|editor, cx| editor.active().unwrap().read(cx).cursor(cx));
    assert_eq!(cursor, (1, 24));
    ui.shot("603-resumo-do-build");

    fs::write(folder.join("Program.cs"), "Console.WriteLine(\"oi\");\n").unwrap();
    ui.act(BuildProject);
    ui.wait_until("o fim da compilação", |ui| {
        ui.output_of(OutputSource::Build).contains("1 com êxito, 0 com falha")
    });
}
