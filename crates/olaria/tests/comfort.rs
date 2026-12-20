//! Menus, scale, zoom, autosave and where to run.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, path::PathBuf};

use common::Ui;
use gpui_kit::{
    App, Modifiers, PlatformInput, ScrollDelta, ScrollEvent,
    component::{ActiveTheme as _, WindowExt as _},
    point, px,
    test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _},
};
use olaria::{
    actions::{Debug, ResetScale, Run, RunOutside, SetAutoSave, SetEditorZoom},
    theme::code_size,
    views::editor::DocumentPanel,
};
use olaria_core::config::settings::{AutoSave, Settings};

impl Ui {
    /// A project with two files and the first one open.
    fn open_shop(auto_save: AutoSave) -> Self {
        let mut ui = Self::new();
        fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
        fs::write(ui.file(), "um\n").unwrap();
        fs::write(ui.home.join("B.cs"), "dois\n").unwrap();
        ui.open_solution(ui.home.join("Loja.csproj"));
        ui.double_click("A.cs");
        ui.act(SetAutoSave(auto_save));
        ui
    }

    fn file(&self) -> PathBuf {
        self.home.join("A.cs")
    }

    fn on_disk(&self) -> String {
        fs::read_to_string(self.file()).unwrap()
    }

    /// Types at the start of the file, without waiting for anything.
    fn start_typing(&mut self, text: &str) {
        self.with(|window, cx| {
            window.press("ctrl-home", cx);
            window.input(text, cx);
        });
    }

    fn text(&mut self) -> String {
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            let editor = workspace.read(cx).editor().unwrap().read(cx);
            editor.active().unwrap().read(cx).text(cx).to_string()
        })
    }

    fn settings(&mut self) -> Settings {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).settings().clone())
    }

    fn asks_something(&mut self) -> bool {
        self.with(|window, cx| window.has_active_dialog(cx))
    }

    /// Leaves the file in conflict: changed on screen and on disk.
    fn with_conflict() -> Self {
        let mut ui = Self::open_shop(AutoSave::AfterDelay);
        fs::write(ui.file(), "outro programa\n").unwrap();
        ui.start_typing("meu ");
        ui.settle();
        ui
    }
}

#[test]
fn menus_open_run_and_show_the_current_choices() {
    let mut ui = Ui::open_shop(AutoSave::AfterDelay);
    // Create and open live in the menu, not in the toolbar.
    assert!(!ui.shows("Novo projeto (Ctrl+Shift+N)"));

    ui.click("Arquivo");
    assert!(ui.shows("Novo projeto..."));
    ui.shot("60-menu-arquivo");
    ui.press("right");
    assert!(ui.shows("Desfazer") && !ui.shows("Novo projeto..."));
    ui.press("right");
    assert!(ui.shows("Zoom do editor: 100%"));
    ui.shot("69-menu-exibir");
    ui.click("Tema escuro");
    assert!(!ui.shows("Tema escuro"));
    assert!(ui.with(|_, cx| cx.theme().mode.is_dark()));

    ui.click("Depurar");
    ui.shot("70-menu-depurar-escuro");
    ui.press("escape");

    // From the keyboard, the option acts on the editor that had focus.
    ui.double_click("A.cs");
    ui.start_typing("x");
    ui.click("Editar");
    ui.press("down");
    ui.press("enter");
    assert_eq!(ui.text(), "um\n");

    // Escape closes and returns focus to whoever had it.
    ui.click("Exibir");
    ui.press("escape");
    assert!(!ui.shows("Tema escuro"));
    ui.with(|window, cx| window.input("y", cx));
    assert!(ui.text().contains('y'));
}

#[test]
fn submenu_changes_the_setting() {
    let mut ui = Ui::open_shop(AutoSave::AfterDelay);
    ui.click("Arquivo");
    ui.click("Salvar automaticamente");
    assert!(ui.shows("Desligado"), "o submenu não abriu");
    ui.shot("61-submenu");
    ui.click("Desligado");
    assert_eq!(ui.settings().auto_save, AutoSave::Off);
}

#[test]
fn shortcuts_scale_the_whole_application() {
    let mut ui = Ui::open_shop(AutoSave::Off);
    let button = |ui: &mut Ui| ui.with(|window, _| window.find_by_label("Arquivo").bounds());
    let before = button(&mut ui);
    ui.press("ctrl-=");
    ui.press("ctrl-+");
    assert_eq!(ui.settings().app_scale, 130);
    assert!(button(&mut ui).size.width > before.size.width);
    ui.shot("62-escala-130");
    for _ in 0..9 {
        ui.press("ctrl-=");
    }
    assert_eq!(ui.settings().app_scale, 150);
    ui.press("ctrl-0");
    assert_eq!(button(&mut ui), before);
    for _ in 0..9 {
        ui.press("ctrl--");
    }
    assert_eq!(ui.settings().app_scale, 80);
    ui.shot("63-escala-80");

    // The choice still applies next time.
    let mut ui = ui.crash_and_reopen();
    assert_eq!(ui.settings().app_scale, 80);
    ui.act(ResetScale);
    assert_eq!(ui.settings().app_scale, 100);
}

#[test]
fn mouse_wheel_zooms_only_the_code() {
    let mut ui = Ui::open_shop(AutoSave::Off);
    let scroll = |ui: &mut Ui, lines: f32, control: bool| {
        ui.with(|window, cx| {
            let event = ScrollEvent {
                position: point(px(500.), px(300.)),
                delta: ScrollDelta::Lines(point(0., lines)),
                modifiers: Modifiers { control, ..Modifiers::default() },
                ..ScrollEvent::default()
            };
            window.pointer_move(event.position, None, cx);
            window.dispatch_event(PlatformInput::Scroll(event), cx);
        });
        ui.settle();
    };
    let size = |ui: &mut Ui| ui.with(|_, cx| code_size(cx));
    let before = size(&mut ui);
    scroll(&mut ui, 1., true);
    scroll(&mut ui, 1., true);
    assert_eq!((ui.settings().editor_zoom, ui.settings().app_scale), (120, 100));
    assert!(size(&mut ui) > before);
    scroll(&mut ui, 1., false);
    assert_eq!(ui.settings().editor_zoom, 120);
    ui.act(SetEditorZoom(50));
    scroll(&mut ui, -1., true);
    assert_eq!(ui.settings().editor_zoom, 50);
    ui.act(SetEditorZoom(200));
    assert!(ui.shows("Mudar o zoom do editor, em 200%"));
    ui.shot("64-zoom-200");
}

#[test]
fn typing_is_saved_after_a_pause() {
    let mut ui = Ui::open_shop(AutoSave::AfterDelay);
    ui.start_typing("novo  ");
    assert_eq!(ui.on_disk(), "um\n");
    ui.settle();
    // The space that was just typed is still there.
    assert_eq!(ui.on_disk(), "novo  um\n");
    assert!(!ui.shows("Fechar A.cs, com alterações não salvas"));
    ui.shot("65-salvo-sozinho");
}

#[test]
fn typing_during_a_save_is_not_mistaken_for_another_program() {
    let mut ui = Ui::open_shop(AutoSave::AfterDelay);
    // The second key lands on a different step of the save on each iteration.
    for steps in 1..30 {
        ui.start_typing("a");
        // Save right away: advancing the test clock would finish the save in one go.
        ui.with(|window, cx| {
            window.dispatch_action(Box::new(SetAutoSave(AutoSave::Off)), cx);
            window.dispatch_action(Box::new(SetAutoSave(AutoSave::AfterDelay)), cx);
        });
        for _ in 0..steps {
            ui.cx.background_executor().tick();
        }
        ui.start_typing("b");
        ui.settle();
        assert!(!ui.shows("Manter a minha"), "falso conflito no passo {steps}");
        assert_eq!(ui.on_disk(), ui.text());
    }
}

#[test]
fn leaving_the_tab_saves_it() {
    let mut ui = Ui::open_shop(AutoSave::OnLeave);
    ui.start_typing("novo ");
    ui.settle();
    assert_eq!(ui.on_disk(), "um\n");
    ui.double_click("B.cs");
    assert_eq!(ui.on_disk(), "novo um\n");
}

#[test]
fn closing_right_after_typing_saves_without_asking() {
    let mut ui = Ui::open_shop(AutoSave::AfterDelay);
    ui.start_typing("novo ");
    ui.press("ctrl-w");
    assert!(!ui.asks_something());
    assert_eq!(ui.on_disk(), "novo um\n");
}

#[test]
fn change_by_another_program_pauses_instead_of_overwriting() {
    let mut ui = Ui::with_conflict();
    assert_eq!(ui.on_disk(), "outro programa\n");
    assert!(ui.shows("Manter a minha") && ui.shows("Usar a do disco"));
    ui.shot("66-conflito");
    // Continuing to type does not overwrite it.
    ui.start_typing("mais ");
    ui.settle();
    assert_eq!(ui.on_disk(), "outro programa\n");

    ui.click("Ver a diferença");
    ui.shot("67-diferenca");
    ui.double_click("A.cs");
    ui.click("Manter a minha");
    assert_eq!(ui.on_disk(), "mais meu um\n");
    assert!(!ui.shows("Manter a minha"));
    ui.start_typing("e ");
    ui.settle();
    assert_eq!(ui.on_disk(), "e mais meu um\n");
}

#[test]
fn conflict_can_take_the_version_on_disk() {
    let mut ui = Ui::with_conflict();
    ui.click("Usar a do disco");
    assert_eq!(ui.text(), "outro programa\n");
    assert!(!ui.shows("Usar a do disco"));
}

#[test]
fn failure_to_save_is_shown_and_can_be_retried() {
    let mut ui = Ui::open_shop(AutoSave::AfterDelay);
    // The folder disappears for a moment, as with a removed disk.
    let hidden = ui.home.with_extension("escondida");
    fs::rename(&ui.home, &hidden).unwrap();
    ui.start_typing("novo ");
    ui.settle();
    assert!(ui.shows("Tentar de novo"));
    fs::rename(&hidden, &ui.home).unwrap();
    ui.click("Tentar de novo");
    assert_eq!(ui.on_disk(), "novo um\n");
}

#[test]
fn deleted_file_is_not_brought_back_silently() {
    let mut ui = Ui::open_shop(AutoSave::AfterDelay);
    fs::remove_file(ui.file()).unwrap();
    ui.start_typing("x");
    ui.settle();
    assert!(!ui.file().exists());
    assert!(ui.shows("Tentar de novo"));
    // With nothing to save, the notice has nothing left to say.
    ui.press("ctrl-z");
    assert!(!ui.shows("Tentar de novo"));
}

#[test]
fn quick_changes_keep_the_last_choice() {
    let mut ui = Ui::open_shop(AutoSave::Off);
    for zoom in [50, 75, 125, 150, 200] {
        ui.with(|window, cx| window.dispatch_action(Box::new(SetEditorZoom(zoom)), cx));
    }
    ui.settle();
    assert_eq!(ui.crash_and_reopen().settings().editor_zoom, 200);
}

#[test]
#[ignore = "usa o SDK do .NET"]
fn program_runs_in_the_system_terminal() {
    let program = "Console.WriteLine($\"soma {40 + 2}\");\nThread.Sleep(3000);\nreturn 7;\n";
    let (mut ui, _) = Ui::open_console(program);
    ui.fake_system_terminal();
    ui.click("Onde executar");
    ui.shot("68-onde-executar");
    ui.click("Terminal do Linux");
    ui.act(Run);
    ui.wait_until("o programa responder", |ui| ui.system_terminal().contains("soma 42"));
    assert_eq!(ui.terminal(), "");
    assert!(ui.shows("Parar"));
    ui.wait_until("o programa terminar", |ui| ui.system_terminal().contains("código 7"));
    ui.wait_until("a Olaria perceber", |ui| !ui.shows("Parar"));
}

#[test]
#[ignore = "usa o SDK do .NET e o netcoredbg"]
fn debugs_in_the_system_terminal() {
    let (mut ui, _) = Ui::open_console("Console.WriteLine($\"soma {40 + 2}\");\n");
    ui.fake_system_terminal();
    ui.act(RunOutside(true));
    ui.act(Debug);
    ui.wait_until("o programa escrever", |ui| ui.system_terminal().contains("soma 42"));
    ui.wait_until("a mensagem final", |ui| ui.system_terminal().contains("Pressione Enter"));
    ui.wait_until("a Olaria perceber", |ui| !ui.shows("Parar"));
    assert_eq!(ui.terminal(), "");
}

/// Renames a variable at every occurrence, moves a method, comments it and undoes, as in
/// Visual Studio's Edit › Advanced.
#[test]
fn several_cursors_rename_move_and_comment() {
    const CODE: &str = "class Loja\n{\n    int Soma()\n    {\n        var a = 1;\n        return \
                        a + a;\n    }\n\n    void Vazio() { }\n}\n";
    let mut ui = Ui::open_shop(AutoSave::Off);
    fs::write(ui.file(), CODE).unwrap();
    let workspace = ui.workspace.clone();
    let document = ui.with(|window, cx| {
        let document = workspace.read(cx).editor().unwrap().read(cx).active().unwrap().clone();
        document.update(cx, |document, cx| {
            document.restore_unsaved(CODE.into(), window, cx);
            document.go_to((4, 12), window, cx);
            document.focus(window, cx);
        });
        document
    });
    ui.settle();

    ui.press("shift-alt-;");
    let count = ui.with(|_, cx| document.read(cx).selections(cx).len());
    assert_eq!(count, 3);
    ui.shot("200-varios-cursores");
    ui.type_text("valor");
    assert!(ui.text().contains("var valor = 1;\n        return valor + valor;"));
    ui.press("escape");

    // The whole method, from its signature to the closing brace, goes below the other one.
    let lines = |document: &DocumentPanel, cx: &App, from: u32, to: u32| {
        let text = document.text(cx);
        let start = text.split_inclusive('\n').take(from as usize).map(str::len).sum::<usize>();
        let end = text.split_inclusive('\n').take(to as usize).map(str::len).sum::<usize>();
        (start, end)
    };
    ui.with(|_, cx| {
        let (start, end) = lines(document.read(cx), cx, 2, 7);
        let editor = document.read(cx).editor().clone();
        editor.update(cx, |editor, cx| editor.set_selections(vec![(start..end, false)], cx));
    });
    ui.press("alt-down");
    ui.press("alt-down");
    let moved = "{\n\n    void Vazio() { }\n    int Soma()\n";
    assert!(ui.text().contains(moved), "{}", ui.text());

    ui.press("ctrl-k ctrl-c");
    assert!(ui.text().contains("    // int Soma()\n    // {\n    //     var valor = 1;"));
    ui.shot("202-comentar");
    ui.press("ctrl-z");
    assert!(ui.text().contains(moved));
    assert!(!ui.text().contains("//"));

    ui.click("Editar");
    ui.click("Avançado");
    assert!(ui.shows("Alternar comentário de bloco"));
    ui.shot("203-menu-avancado");
    // An item whose shortcut is a chord also works from the menu.
    ui.click("Alternar comentário de linha");
    assert!(ui.text().contains("    // int Soma()\n"), "{}", ui.text());
}
