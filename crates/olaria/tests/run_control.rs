//! Running to a line, into one call and the external code (OLARIA-051).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use common::Ui;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _};
use olaria::{integrations::debugger::Debugger, views::editor::DebugPanelKind};

const PROGRAM: &str = r#"var total = 0;

for (var lote = 1; lote <= 3; lote++)
{
    total += Somar(Dobrar(lote), Ler());
}
Console.WriteLine(total);
int[] pesos = [3, 1, 2];
Array.Sort(pesos, Comparar);
Console.WriteLine(pesos[0]);
Console.WriteLine("fim");

static int Somar(int primeiro, int segundo)
{
    return primeiro + segundo;
}

static int Dobrar(int valor)
{
    return valor * 2;
}

static int Ler()
{
    return 1;
}

static int Comparar(int primeiro, int segundo)
{
    return primeiro - segundo;
}
"#;

impl Ui {
    /// Call and line, 1-based, where the program is stopped.
    fn stop(&mut self) -> Option<(String, u32)> {
        self.read_debugger(|debugger| {
            let frame = debugger.stopped()?.frames.first()?;
            Some((frame.name.clone(), frame.source.as_ref()?.1 + 1))
        })
    }

    fn wait_stop(&mut self, call: &str, line: u32) {
        self.wait_until(&format!("parar em {call}, linha {line}"), |ui| {
            ui.stop().is_some_and(|(name, at)| name.contains(call) && at == line)
        });
    }

    fn go_to_line(&mut self, line: usize) {
        self.press("ctrl-home");
        for _ in 1..line {
            self.press("down");
        }
    }

    fn total(&mut self) -> Option<String> {
        let rows = self.read_debugger(Debugger::locals);
        rows.into_iter().find(|row| row.path == "total").map(|row| row.variable.value)
    }

    fn text_position(&mut self, line: usize) -> gpui_kit::Point<gpui_kit::Pixels> {
        self.read_editor(|editor, cx| {
            let state = editor.active().unwrap().read(cx).editor().read(cx);
            let row = state.row_bounds(line - 1).unwrap();
            gpui_kit::point(row.left() + gpui_kit::px(220.), row.center().y)
        })
    }
}

#[test]
#[ignore = "baixa o netcoredbg e usa o SDK do .NET"]
fn runs_to_the_cursor_to_the_click_and_into_a_call() {
    let (mut ui, folder) = Ui::open_console(PROGRAM);
    let path = folder.join("Program.cs");
    let debugger = ui.read_editor(|editor, _| editor.debugger().clone());

    // Starts the program, without a breakpoint.
    ui.go_to_line(5);
    ui.press("ctrl-f10");
    ui.wait_stop("Main", 5);
    assert!(ui.read_debugger(|debugger| debugger.breakpoints().is_empty()));

    // Into the third call to happen: the others run in one go.
    ui.wait_until("as chamadas da linha", |ui| {
        let calls = |debugger: &Debugger| {
            debugger.calls().iter().map(|(name, _)| name.clone()).collect::<Vec<_>>()
        };
        ui.read_debugger(calls) == ["Dobrar", "Ler", "Somar"]
    });
    ui.click("Depurar");
    ui.hover("Entrar em específico");
    ui.settle();
    ui.shot("522-entrar-em-especifico");
    ui.press("escape");
    ui.press("escape");
    let mut tries = 0;
    ui.wait_seconds(240, "o C# responder e o programa entrar em Somar", |ui| {
        if tries % 20 == 0 && ui.stop().is_some_and(|(call, _)| call.contains("Main")) {
            ui.act(olaria::actions::StepIntoCall(2));
        }
        tries += 1;
        ui.stop().is_some_and(|(call, _)| call.contains("Somar"))
    });
    ui.press("shift-f11");
    ui.wait_stop("Main", 5);

    // The next time around: a breakpoint on the way comes first.
    ui.with(|_, cx| debugger.update(cx, |it, cx| it.toggle_breakpoint(&path, 14, cx)));
    ui.go_to_line(7);
    ui.press("ctrl-f10");
    ui.wait_stop("Somar", 15);
    // By force, it does not.
    ui.with(|_, cx| debugger.update(cx, |it, cx| it.toggle_breakpoint(&path, 30, cx)));
    ui.go_to_line(7);
    ui.shot("520-executar-ate-o-cursor");
    ui.press("ctrl-shift-alt-f10");
    ui.wait_stop("Main", 7);
    ui.wait_until("o total", |ui| ui.total().as_deref() == Some("15"));

    // The breakpoints are back, and the stack of `Array.Sort` is one line.
    ui.press("f5");
    ui.wait_stop("Comparar", 31);
    ui.act(olaria::actions::ShowDebugWindow(DebugPanelKind::CallStack));
    // How many stretches of the stack are external depends on the runtime.
    let external = |ui: &mut Ui| {
        ui.with(|window, _| {
            let found = window.find_all_by_label("[Código externo]");
            found.first().map(|it| it.bounds().center())
        })
    };
    ui.wait_until("a pilha", |ui| external(ui).is_some());
    ui.shot("523-codigo-externo");
    let line = external(&mut ui).unwrap();
    ui.right_click_at(line);
    ui.click("Mostrar código externo");
    assert!(external(&mut ui).is_none());
    ui.act(olaria::actions::ToggleExternalCode);
    assert!(external(&mut ui).is_some());

    // Run to Click.
    ui.with(|_, cx| debugger.update(cx, |it, cx| it.toggle_breakpoint(&path, 30, cx)));
    ui.go_to_line(1);
    let position = ui.text_position(11);
    ui.with(|window, cx| window.pointer_move(position, None, cx));
    ui.wait_until("a seta aparecer", |ui| ui.shows("Executar até a linha 11"));
    ui.shot("521-run-to-click");
    ui.click("Executar até a linha 11");
    ui.wait_stop("Main", 11);
    ui.press("f5");
    ui.wait_until("o programa terminar", |ui| !ui.read_debugger(Debugger::is_active));

    // A line without code starts nothing.
    ui.go_to_line(2);
    ui.press("ctrl-f10");
    assert!(!ui.read_debugger(Debugger::is_active));
}
