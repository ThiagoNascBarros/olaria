//! Debugging with netcoredbg and the real SDK.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use common::Ui;
use gpui_kit::test::TestWindowExt as _;
use olaria::{
    integrations::debugger::Debugger,
    views::editor::{DebugPanelKind, EditorView},
};

const PROGRAM: &str = r#"Console.Write("Nome? ");
var nome = Console.ReadLine();
var itens = new List<int> { 10, 20, 30 };
var total = 0;
foreach (var item in itens)
{
    total = Somar(total, item);
}
Console.WriteLine($"{nome}: {total}");
throw new InvalidOperationException("acabou o barro");

static int Somar(int a, int b)
{
    var soma = a + b;
    return soma;
}
"#;

impl Ui {
    fn editor<R>(&mut self, read: impl FnOnce(&EditorView, &gpui_kit::App) -> R) -> R {
        let workspace = self.workspace.clone();
        self.with(|_, cx| read(workspace.read(cx).editor().unwrap().read(cx), cx))
    }

    fn debugger<R>(&mut self, read: impl FnOnce(&Debugger) -> R) -> R {
        self.editor(|editor, cx| read(editor.debugger().read(cx)))
    }

    fn go_to_line(&mut self, line: usize) {
        self.press("ctrl-home");
        for _ in 1..line {
            self.press("down");
        }
    }

    /// Line where the program is paused, 1-based.
    fn stopped_line(&mut self) -> Option<u32> {
        self.debugger(|debugger| {
            let stopped = debugger.stopped()?;
            Some(stopped.frames.get(stopped.frame)?.source.as_ref()?.1 + 1)
        })
    }

    fn local(&mut self, name: &str) -> Option<String> {
        self.debugger(|debugger| {
            let mut rows = debugger.locals().into_iter();
            rows.find(|row| row.path == name).map(|row| row.variable.value)
        })
    }

    fn wait_line(&mut self, line: u32) {
        self.wait_until(&format!("parar na linha {line}"), |ui| ui.stopped_line() == Some(line));
    }

    fn show_panel(&mut self, kind: DebugPanelKind) {
        let workspace = self.workspace.clone();
        self.with(|window, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor.update(cx, |editor, cx| editor.show_debug_panel(kind, window, cx));
        });
        self.settle();
    }

    fn click_margin(&mut self, line: usize) {
        let position = self.editor(|editor, cx| {
            let state = editor.active().unwrap().read(cx).editor().read(cx);
            let row = state.row_bounds(line - 1).unwrap();
            gpui_kit::point(row.left() + gpui_kit::px(12.), row.center().y)
        });
        self.click_at(position, 1);
    }
}

#[test]
#[ignore = "baixa o netcoredbg e usa o SDK do .NET"]
fn stops_steps_shows_values_and_explains_the_exception() {
    let (mut ui, _) = Ui::open_console(PROGRAM);

    ui.click_margin(7);
    ui.go_to_line(14);
    ui.press("f9");
    ui.press("alt-f9 c");
    ui.with(|window, cx| window.input("b == 20", cx));
    ui.press("enter");
    ui.press("escape");
    let points = ui.debugger(|debugger| debugger.breakpoints().to_vec());
    let lines: Vec<_> = points.iter().map(|point| point.line + 1).collect();
    assert_eq!(lines, [7, 14]);
    assert_eq!(points[1].condition.as_deref(), Some("b == 20"));

    ui.press("f5");
    ui.wait_until("o programa pedir o nome", |ui| ui.terminal().contains("Nome?"));
    ui.type_text("Zé");
    ui.press("enter");
    ui.wait_line(7);
    ui.wait_until("as variáveis chegarem", |ui| ui.local("total").is_some());
    assert_eq!(ui.local("nome").as_deref(), Some("\"Zé\""));
    ui.shot("39-parado");
    ui.click("Expandir itens");
    ui.wait_until("os campos chegarem", |ui| ui.local("itens.Count").as_deref() == Some("3"));
    ui.shot("40-depurando");

    // The condition only holds on the second iteration.
    ui.click_margin(7);
    ui.press("f5");
    ui.wait_line(14);
    ui.wait_until("as variáveis chegarem", |ui| ui.local("b").as_deref() == Some("20"));
    ui.press("f10");
    ui.wait_line(15);
    ui.wait_until("a soma mudar", |ui| ui.local("soma").as_deref() == Some("30"));
    ui.show_panel(DebugPanelKind::CallStack);
    ui.shot("41-pilha");
    ui.press("shift-f11");
    ui.wait_line(7);

    ui.press("f5");
    ui.wait_line(10);
    ui.wait_until("a exceção ser explicada", |ui| {
        ui.debugger(|debugger| {
            let reason = debugger.stopped().and_then(|stopped| stopped.reason.clone());
            reason.is_some_and(|reason| reason.contains("acabou o barro"))
        })
    });
    ui.shot("42-excecao");
    assert!(ui.terminal().contains("Zé: 60"));
    ui.press("shift-f5");
    ui.wait_until("encerrar", |ui| !ui.debugger(Debugger::is_active));
    assert!(!ui.shows("Parar"));
}

#[test]
fn breakpoints_follow_the_code_and_come_back() {
    let mut ui = Ui::new();
    std::fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
    std::fs::write(ui.home.join("Program.cs"), PROGRAM).unwrap();
    ui.open_solution(ui.home.join("Loja.csproj"));
    ui.double_click("Program.cs");
    ui.click_margin(3);
    ui.press("ctrl-home");
    ui.press("enter");
    let lines = |ui: &mut Ui| -> Vec<usize> {
        ui.debugger(|debugger| debugger.breakpoints().iter().map(|point| point.line + 1).collect())
    };
    assert_eq!(lines(&mut ui), [4]);
    ui.wait_until("a sessão ser guardada", |ui| ui.saved_sessions().contains("\"line\": 3"));
    let mut ui = ui.crash_and_reopen();
    ui.open_solution(ui.home.join("Loja.csproj"));
    assert_eq!(lines(&mut ui), [4]);
    // A second click in the same place removes the breakpoint.
    ui.click_margin(4);
    assert!(lines(&mut ui).is_empty());
}
