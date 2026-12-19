//! Complete flows in the window, with a real disk.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf};

use common::Ui;
use gpui_kit::{component::input, test::TestWindowExt as _};
use olaria_core::config::settings::AutoSave;

impl Ui {
    fn project(&self) -> PathBuf {
        self.home.join("projetos/Loja/Loja.Cli")
    }

    /// Creates the project through the UI and reaches the editor with `Program.cs` open.
    fn create_project(&mut self) {
        self.click("Criar um projeto");
        self.fill("name", "Loja.Cli");
        self.fill("solution", "Loja");
        self.click("Criar projeto");
    }

    fn program(&self) -> PathBuf {
        self.project().join("Program.cs")
    }

    /// Types at the start of the open file.
    fn type_at_start(&mut self, text: &str) {
        self.press("ctrl-home");
        self.with(|window, cx| window.input(text, cx));
        self.settle();
    }

    fn active_text(&mut self) -> String {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.active().unwrap().read(cx).text(cx).to_string()
        })
    }

    fn cursor(&mut self) -> (u32, u32) {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.active().unwrap().read(cx).cursor(cx)
        })
    }

    fn open_tabs(&mut self) -> usize {
        let workspace = self.workspace.clone();
        self.with(|_, cx| match workspace.read(cx).editor() {
            Some(editor) => editor.read(cx).documents().count(),
            None => 0,
        })
    }
}

const HELLO: &str = "Console.WriteLine(\"Hello, World!\");\n";

#[test]
fn creates_edits_and_saves_a_console_project() {
    let mut ui = Ui::new();
    ui.shot("01-inicio");

    ui.click("Criar um projeto");
    ui.fill("name", "1 inválido");
    ui.shot("02-criar-com-erro");
    ui.fill("name", "Loja.Cli");
    ui.fill("solution", "Loja");
    ui.shot("03-criar");
    ui.click("Criar projeto");
    ui.shot("04-editor");
    assert_eq!(ui.active_text(), HELLO);

    ui.type_at_start("// ação\n");
    ui.click("Mudar para o tema escuro");
    ui.shot("05-editor-escuro");
    ui.press("ctrl-s");

    let saved = fs::read_to_string(ui.program()).unwrap();
    assert_eq!(saved, format!("\u{feff}// ação\n{HELLO}"));
}

#[test]
fn solution_name_follows_the_project_until_edited() {
    let mut ui = Ui::new();
    ui.click("Criar um projeto");
    ui.fill("name", "Agenda");
    ui.click("Criar projeto");
    assert!(ui.home.join("projetos/Agenda/Agenda/Agenda.csproj").exists());
}

#[test]
fn same_folder_option_skips_the_inner_folder() {
    let mut ui = Ui::new();
    ui.click("Criar um projeto");
    ui.fill("name", "Agenda");
    ui.click("Colocar a solução e o projeto na mesma pasta");
    ui.click("Criar projeto");
    assert!(ui.home.join("projetos/Agenda/Agenda.csproj").exists());
    assert_eq!(ui.active_text(), HELLO);
}

#[test]
fn creation_failure_keeps_the_form_and_explains() {
    let mut ui = Ui::new();
    fs::create_dir_all(ui.home.join("projetos/Loja")).unwrap();
    ui.create_project();
    ui.shot("06-criar-falhou");

    assert!(ui.shows("Criar projeto"), "o formulário continua na tela");
    assert_eq!(ui.open_tabs(), 0);
    assert_eq!(fs::read_dir(ui.home.join("projetos/Loja")).unwrap().count(), 0);
}

#[test]
fn long_solution_name_keeps_the_title_bar_usable() {
    let mut ui = Ui::new();
    ui.click("Criar um projeto");
    ui.fill("name", "App");
    ui.fill("solution", &"NomeMuitoLongo".repeat(7));
    ui.click("Criar projeto");
    ui.shot("10-nome-longo");
    assert!(ui.right_edge("Mudar para o tema escuro") <= 1440.);
}

#[test]
fn opening_the_same_file_twice_keeps_one_tab() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.double_click("Loja.Cli.csproj");
    ui.double_click("Program.cs");
    ui.double_click("Loja.Cli.csproj");
    assert_eq!(ui.open_tabs(), 2);
    assert!(ui.active_text().starts_with("<Project Sdk="), "{}", ui.active_text());
}

#[test]
fn closing_a_dirty_tab_asks_and_cancel_keeps_it() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.type_at_start("// novo\n");

    ui.press("ctrl-w");
    ui.shot("07-salvar-alteracoes");
    ui.click("Cancelar");
    assert_eq!(ui.open_tabs(), 1);
    assert!(ui.active_text().starts_with("// novo"));

    ui.press("ctrl-w");
    ui.click("Não salvar");
    assert_eq!(ui.open_tabs(), 0);
    assert_eq!(fs::read_to_string(ui.program()).unwrap(), format!("\u{feff}{HELLO}"));
}

#[test]
fn closing_the_solution_can_save_first() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.type_at_start("// novo\n");
    ui.with(|window, cx| window.dispatch_action(Box::new(olaria::actions::CloseSolution), cx));
    ui.settle();
    ui.click("Salvar");

    assert!(fs::read_to_string(ui.program()).unwrap().contains("// novo"));
    assert!(ui.shows("Abrir Loja.slnx em ~/projetos/Loja"));
    ui.shot("08-inicio-com-recente");
}

#[test]
fn saving_over_an_external_change_asks_first() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.type_at_start("// meu\n");
    fs::write(ui.program(), "// de fora\n").unwrap();

    ui.press("ctrl-s");
    ui.shot("09-conflito");
    ui.click("Cancelar");
    assert_eq!(fs::read_to_string(ui.program()).unwrap(), "// de fora\n");
    assert!(ui.active_text().starts_with("// meu"));

    ui.press("ctrl-s");
    ui.click("Recarregar");
    assert_eq!(ui.active_text(), "// de fora\n");

    ui.type_at_start("// meu\n");
    fs::write(ui.program(), "// outro\n").unwrap();
    ui.press("ctrl-s");
    ui.click("Sobrescrever");
    assert_eq!(fs::read_to_string(ui.program()).unwrap(), "// meu\n// de fora\n");
}

#[test]
fn undoing_back_to_the_saved_text_is_not_dirty() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.type_at_start("x");
    ui.press("ctrl-z");
    assert_eq!(ui.active_text(), HELLO);
    ui.press("ctrl-w");
    assert_eq!(ui.open_tabs(), 0, "não deve perguntar nada");
}

#[test]
fn missing_recent_project_can_be_forgotten() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.with(|window, cx| window.dispatch_action(Box::new(olaria::actions::CloseSolution), cx));
    ui.settle();
    fs::remove_dir_all(ui.home.join("projetos/Loja")).unwrap();

    ui.click("Abrir Loja.slnx em ~/projetos/Loja");
    ui.click("Remover");
    assert!(!ui.shows("Abrir Loja.slnx em ~/projetos/Loja"));
}

#[test]
fn window_with_unsaved_changes_does_not_close_silently() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.type_at_start("// novo\n");
    ui.press("ctrl-q");
    assert!(ui.shows("Não salvar"), "a pergunta precisa aparecer");
    ui.click("Cancelar");
    assert_eq!(ui.open_tabs(), 1);
}

#[test]
fn shortcuts_still_work_after_closing_a_tab_with_the_mouse() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.double_click("Loja.Cli.csproj");
    ui.click("Fechar Loja.Cli.csproj");
    assert_eq!(ui.open_tabs(), 1);

    ui.with(|window, cx| window.input("x", cx));
    ui.settle();
    assert!(ui.active_text().contains('x'), "a digitação vai para a aba que sobrou");
    ui.press("ctrl-s");
    assert!(fs::read_to_string(ui.program()).unwrap().contains('x'));

    ui.click("Fechar Program.cs");
    assert_eq!(ui.open_tabs(), 0);
    ui.press("ctrl-shift-n");
    assert!(ui.shows("Criar projeto"), "sem abas, os atalhos ainda chegam à janela");
}

/// Interrupts saving at different points, undoes and closes. The disk must end up equal to the
/// last text seen, with or without a prompt.
#[test]
fn closing_during_a_save_never_loses_the_last_edit() {
    let mut ui = Ui::new();
    ui.create_project();
    for steps in 0..6 {
        ui.type_at_start("x");
        ui.with(|window, cx| window.press("ctrl-s", cx));
        for _ in 0..steps {
            ui.cx.background_executor().tick();
        }
        ui.with(|window, cx| {
            window.press("ctrl-z", cx);
            window.press("ctrl-w", cx);
        });
        ui.settle();
        if ui.open_tabs() == 1 {
            ui.click("Salvar");
        }
        assert_eq!(ui.open_tabs(), 0, "passo {steps}");
        let disk = fs::read_to_string(ui.program()).unwrap();
        assert_eq!(disk, format!("\u{feff}{HELLO}"), "passo {steps}");
        ui.double_click("Program.cs");
    }
}

#[test]
fn finds_text_in_files_and_jumps_to_the_line() {
    let mut ui = Ui::new();
    ui.create_project();
    let other = ui.project().join("Pedido.cs");
    fs::write(&other, "class Pedido\n{\n    decimal Desconto;\n}\n").unwrap();
    ui.type_at_start("// desconto novo\n");

    ui.press("ctrl-shift-f");
    ui.with(|window, cx| window.input("desconto", cx));
    ui.settle();
    ui.shot("11-localizar");
    assert!(ui.shows("Linha 1: // desconto novo"), "o texto ainda não salvo também é buscado");

    ui.click("Linha 3: decimal Desconto;");
    assert!(ui.active_text().starts_with("class Pedido"));
    assert_eq!(ui.cursor(), (3, 13));
}

#[test]
fn go_to_file_opens_by_approximate_name_and_line() {
    let mut ui = Ui::new();
    ui.create_project();
    fs::write(ui.project().join("PedidoService.cs"), "a\nb\nc\n").unwrap();

    ui.press("ctrl-p");
    ui.with(|window, cx| window.input("ps:2", cx));
    ui.settle();
    ui.shot("12-ir-para");
    ui.press("enter");
    assert_eq!(ui.active_text(), "a\nb\nc\n");
    assert_eq!(ui.cursor(), (2, 1));

    ui.press("ctrl-p");
    ui.press("down");
    ui.press("escape");
    ui.with(|window, cx| window.input("x", cx));
    ui.settle();
    assert!(ui.active_text().contains('x'), "o foco volta para o editor");
}

#[test]
fn unsaved_text_survives_a_crash() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.double_click("Loja.Cli.csproj");
    ui.double_click("Program.cs");
    ui.type_at_start("// não salvo\n");
    for _ in 0..8 {
        ui.settle();
    }

    let mut ui = ui.crash_and_reopen();
    ui.click("Abrir Loja.slnx em ~/projetos/Loja");
    assert_eq!(ui.open_tabs(), 2);
    assert_eq!(ui.active_text(), format!("// não salvo\n{HELLO}"));
    assert_eq!(ui.cursor(), (2, 1));
    assert!(ui.shows("Fechar Program.cs, com alterações não salvas"));
    assert_eq!(fs::read_to_string(ui.program()).unwrap(), format!("\u{feff}{HELLO}"));
}

#[test]
fn discarded_text_does_not_come_back() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.type_at_start("// descartado\n");
    for _ in 0..8 {
        ui.settle();
    }
    ui.with(|window, cx| window.dispatch_action(Box::new(olaria::actions::CloseSolution), cx));
    ui.settle();
    ui.click("Não salvar");
    ui.click("Abrir Loja.slnx em ~/projetos/Loja");
    assert_eq!(ui.active_text(), HELLO);
}

#[test]
fn editorconfig_rules_apply_on_save_and_keep_the_cursor() {
    let mut ui = Ui::new();
    ui.create_project();
    let rules = "root = true\n[*.cs]\ntrim_trailing_whitespace = true\nend_of_line = crlf\n";
    fs::write(ui.home.join("projetos/Loja/.editorconfig"), rules).unwrap();
    ui.type_at_start("a;   \nb;");
    ui.press("ctrl-s");
    assert_eq!(ui.active_text(), format!("a;\nb;{HELLO}"));
    assert_eq!(ui.cursor(), (2, 3));
    assert!(fs::read_to_string(ui.program()).unwrap().contains("a;\r\nb;"));
}

#[test]
fn closing_the_solution_interrupts_the_build() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.press("ctrl-shift-b");
    ui.wait_until("a compilação começar", |ui| ui.build_process().is_some());
    assert!(ui.shows("Parar"));
    ui.act(olaria::actions::CloseSolution);
    ui.wait_until("o dotnet ser encerrado", |ui| ui.build_process().is_none());

    // The solution opened next inherits nothing from the previous one.
    ui.open_solution(ui.home.join("projetos/Loja/Loja.slnx"));
    assert!(!ui.shows("Parar"));
}

#[test]
fn stopping_the_build_frees_the_interface() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.press("ctrl-shift-b");
    ui.wait_until("a compilação começar", |ui| ui.build_process().is_some());
    ui.press("shift-f5");
    ui.wait_until("a barra voltar ao normal", |ui| !ui.shows("Parar"));
    assert!(ui.build_process().is_none());
}

#[test]
fn unsaved_text_of_a_deleted_file_is_kept_elsewhere() {
    let mut ui = Ui::new();
    ui.create_project();
    ui.type_at_start("// não salvo\n");
    ui.wait_until("a sessão ser guardada", |ui| ui.saved_sessions().contains("não salvo"));
    let (program, solution) = (ui.program(), ui.home.join("projetos/Loja/Loja.slnx"));
    let mut ui = ui.crash_and_reopen();
    fs::remove_file(program).unwrap();
    ui.open_solution(solution);
    assert_eq!(ui.recovered_texts(), [format!("// não salvo\n{HELLO}")]);
}

/// No menu command may crash the app, whatever the screen or focus.
#[test]
fn every_command_is_safe_everywhere() {
    use olaria::actions::*;
    let commands = || -> Vec<Box<dyn gpui_kit::Action>> {
        vec![
            Box::new(Save),
            Box::new(SaveAll),
            Box::new(ToggleExplorer),
            Box::new(ToggleExplorer),
            Box::new(ToggleOutput),
            Box::new(ToggleOutput),
            Box::new(ShowProblems),
            Box::new(FindInFiles),
            Box::new(GoToFile),
            Box::new(RenameSymbol),
            Box::new(FindReferences),
            Box::new(FormatDocument),
            Box::new(Stop),
            Box::new(Pause),
            Box::new(StepOver),
            Box::new(StepInto),
            Box::new(StepOut),
            Box::new(ToggleBreakpoint),
            Box::new(EditCondition),
            Box::new(SendRequest),
            Box::new(RunTests),
            Box::new(ShowTests),
            Box::new(ShowGit),
            Box::new(ShowHistory),
            Box::new(ManagePackages),
            Box::new(Clean),
            Box::new(Run),
            Box::new(Watch),
            Box::new(Debug),
            Box::new(UseDarkTheme),
            Box::new(UseLightTheme),
            Box::new(UseSystemTheme),
            Box::new(IncreaseScale),
            Box::new(DecreaseScale),
            Box::new(SetAppScale(80)),
            Box::new(ResetScale),
            Box::new(ZoomEditorIn),
            Box::new(ZoomEditorOut),
            Box::new(SetEditorZoom(200)),
            Box::new(SetAutoSave(AutoSave::OnLeave)),
            Box::new(SetAutoSave(AutoSave::AfterDelay)),
            Box::new(SetAutoSave(AutoSave::Off)),
            Box::new(RunOutside(true)),
            Box::new(Run),
            Box::new(Stop),
            Box::new(RunOutside(false)),
            Box::new(input::Undo),
            Box::new(input::Redo),
            Box::new(input::Copy),
            Box::new(input::Cut),
            Box::new(input::Paste),
            Box::new(input::SelectAll),
            Box::new(input::Search),
            Box::new(input::GoToDefinition),
            Box::new(input::ToggleCodeActions),
            Box::new(input::ShowCompletions),
            Box::new(NewTerminal),
            Box::new(CloseDocument),
            Box::new(CloseSolution),
            Box::new(NewProject),
        ]
    };
    let run_all = |ui: &mut Ui| {
        for command in commands() {
            ui.with(|window, cx| window.dispatch_action(command, cx));
            ui.settle();
            ui.press("escape");
        }
    };
    // On the start screen, with a file focused and with the tree focused.
    run_all(&mut Ui::new());
    let mut ui = Ui::new();
    ui.create_project();
    run_all(&mut ui);
    let mut ui = Ui::new();
    ui.create_project();
    ui.click("Program.cs");
    run_all(&mut ui);
}
