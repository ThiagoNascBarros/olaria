//! Conditions, hit counts, filters, messages, functions and the window (OLARIA-050).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::fs;

use common::Ui;
use gpui_kit::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, test::TestEventExt as _};
use olaria::{
    integrations::debugger::Debugger,
    views::editor::{DebugPanelKind, EditorView},
};
use olaria_core::debug::breakpoint::{Breakpoint, BreakpointId, HitCount, HitRule};

const PROGRAM: &str = r#"var soma = 0m;
for (var numero = 1; numero <= 6; numero++)
{
    var pedido = new Pedido(numero, numero * 10);
    soma += pedido.Calcular();
    Console.WriteLine(soma);
}

var relatorio = new Thread(() =>
{
    var linhas = 1;
    Console.WriteLine(linhas);
});
relatorio.Name = "Relatorio";
relatorio.Start();
relatorio.Join();
Console.WriteLine("fim");

class Pedido(int id, decimal preco)
{
    public int Id => id;

    public decimal Calcular()
    {
        return preco * 2;
    }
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

    fn margin(&mut self, line: usize) -> gpui_kit::Point<gpui_kit::Pixels> {
        self.editor(|editor, cx| {
            let state = editor.active().unwrap().read(cx).editor().read(cx);
            let row = state.row_bounds(line - 1).unwrap();
            gpui_kit::point(row.left() + gpui_kit::px(12.), row.center().y)
        })
    }

    fn click_margin(&mut self, line: usize) {
        let position = self.margin(line);
        self.click_at(position, 1);
    }

    fn right_click_margin(&mut self, line: usize) {
        let position = self.margin(line);
        self.with(|window, cx| {
            let button = MouseButton::Right;
            window.pointer_move(position, None, cx);
            let down = MouseDownEvent { button, position, click_count: 1, ..Default::default() };
            let up = MouseUpEvent { button, position, click_count: 1, ..Default::default() };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        });
        self.settle();
    }

    fn points(&mut self) -> Vec<Breakpoint> {
        self.debugger(|debugger| debugger.breakpoints().to_vec())
    }

    /// The breakpoint of a line, 1-based.
    fn point(&mut self, line: usize) -> Breakpoint {
        let mut points = self.points().into_iter();
        points.find(|point| point.function.is_none() && point.line + 1 == line).unwrap()
    }

    fn change(&mut self, line: usize, change: impl FnOnce(&mut Breakpoint)) -> BreakpointId {
        let id = self.point(line).id;
        let debugger = self.editor(|editor, _| editor.debugger().clone());
        self.with(|_, cx| {
            debugger.update(cx, |debugger, cx| debugger.change_breakpoint(id, change, cx));
        });
        id
    }

    fn stopped_line(&mut self) -> Option<u32> {
        self.debugger(|debugger| {
            let stopped = debugger.stopped()?;
            Some(stopped.frames.get(stopped.frame)?.source.as_ref()?.1 + 1)
        })
    }

    fn wait_line(&mut self, line: u32) {
        self.wait_until(&format!("parar na linha {line}"), |ui| ui.stopped_line() == Some(line));
    }

    fn wait_local(&mut self, name: &str, value: &str) {
        self.wait_until(&format!("{name} ser {value}"), |ui| {
            let rows = ui.debugger(Debugger::locals);
            rows.iter().any(|row| row.path == name && row.variable.value == value)
        });
    }

    fn show_panel(&mut self, kind: DebugPanelKind) {
        let workspace = self.workspace.clone();
        self.with(|window, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor.update(cx, |editor, cx| editor.show_debug_panel(kind, window, cx));
        });
        self.settle();
    }

    fn show_output(&mut self) {
        let workspace = self.workspace.clone();
        self.with(|window, cx| {
            let editor = workspace.read(cx).editor().unwrap().clone();
            editor.update(cx, |editor, cx| editor.show_output(window, cx));
        });
        self.settle();
    }
}

#[test]
#[ignore = "baixa o netcoredbg e usa o SDK do .NET"]
fn the_rules_decide_when_the_program_stops() {
    let (mut ui, _) = Ui::open_console(PROGRAM);

    // Only writes, in the line the next one is reached by a step.
    ui.go_to_line(5);
    ui.press("alt-f9 c");
    ui.fill("message", "Pedido {pedido.Id} em $FUNCTION");
    ui.press("enter escape");
    ui.go_to_line(4);
    ui.press("f9");
    ui.press("ctrl-f9");
    assert!(!ui.point(4).enabled);
    ui.go_to_line(6);
    ui.press("alt-f9 c");
    ui.fill("hit-count", "3");
    ui.press("enter");
    ui.shot("510-configuracoes-inline");
    ui.press("escape");
    assert_eq!(ui.point(6).hits, Some(HitCount { rule: HitRule::Equal, count: 3 }));
    // No code here.
    let path = ui.point(6).path;
    let debugger = ui.editor(|editor, _| editor.debugger().clone());
    ui.with(|_, cx| debugger.update(cx, |it, cx| it.toggle_breakpoint(&path, 26, cx)));
    ui.click_margin(12);
    ui.change(12, |point| point.filter = Some("ThreadName == \"Outra\"".into()));

    ui.press("f5");
    ui.wait_line(6);
    ui.wait_local("numero", "3");
    let output = ui.output();
    assert!(output.contains("Pedido 1 em ") && output.contains("Pedido 3 em "), "{output}");
    assert!(!output.contains("Pedido 4 em "), "{output}");
    ui.show_output();
    ui.shot("511-tracepoint-saida");
    let unbound = ui.point(27);
    assert!(ui.debugger(|debugger| debugger.is_unbound(&unbound)));

    // Stepping onto a line that writes also writes.
    ui.change(6, |point| point.hits = Some(HitCount { rule: HitRule::MultipleOf, count: 2 }));
    for line in [7, 2, 2, 3, 4, 5] {
        ui.press("f10");
        ui.wait_until(&format!("ir para a linha {line}"), |ui| {
            ui.debugger(|debugger| debugger.stopped().is_some())
        });
        ui.wait_line(line);
    }
    ui.wait_until("a mensagem", |ui| ui.output().contains("Pedido 4 em "));
    assert_eq!(ui.output().matches("Pedido 4 em ").count(), 1);

    // A function, added while the program is paused.
    ui.press("ctrl-k b");
    ui.type_text("Pedido.Calcular");
    ui.press("enter");
    ui.show_panel(DebugPanelKind::Breakpoints);
    ui.shot("512-janela-pontos");
    ui.press("f5");
    ui.wait_until("parar na função", |ui| ui.stopped_line().is_some_and(|line| line > 20));
    ui.shot("513-ponto-de-funcao");
    ui.click("Habilitar Pedido.Calcular");
    ui.press("f5");
    ui.wait_line(6);
    ui.wait_local("numero", "4");

    // Only on this thread, once, and then the one that waits for it.
    ui.click_margin(11);
    let first = ui.change(11, |point| {
        point.filter = Some("ThreadName == \"Relatorio\"".into());
        point.temporary = true;
    });
    ui.press("f5");
    ui.wait_local("numero", "6");
    ui.press("f5");
    ui.wait_line(11);
    assert!(ui.debugger(|debugger| debugger.breakpoint(first).is_none()));
    ui.press("f5");
    ui.wait_until("o programa terminar", |ui| !ui.debugger(Debugger::is_active));
}

#[test]
fn the_margin_and_the_window_change_the_breakpoints() {
    let (mut ui, _) = Ui::open_console(PROGRAM);
    ui.right_click_margin(5);
    ui.click("Inserir ponto com condição...");
    assert!(ui.shows("Configurações do ponto de interrupção"));
    ui.fill("condition", "soma > 10");
    ui.click("Remover depois de atingido");
    let point = ui.point(5);
    assert!(point.temporary);
    assert_eq!(point.condition.as_deref(), Some("soma > 10"));
    ui.click("Quando a condição vale");
    ui.click("Quando alterado");
    assert!(ui.point(5).when_changed);

    // The settings of another one take the place.
    ui.press("escape");
    ui.go_to_line(12);
    ui.press("alt-f9 c");
    ui.fill("filter", "ThreadId = ");
    ui.click("Habilitar somente depois de");
    ui.click("Program.cs, linha 5");
    assert_eq!(ui.point(12).after, Some(point.id));
    ui.fill("filter", "x");
    ui.press("backspace");
    ui.click("Fechar configurações do ponto");
    assert!(!ui.shows("Configurações do ponto de interrupção"));
    assert_eq!(ui.point(12).filter, None);

    ui.right_click_margin(12);
    ui.click("Desabilitar ponto");
    assert!(!ui.point(12).enabled);
    ui.right_click_margin(12);
    ui.click("Editar rótulos...");
    ui.type_text("relatorio, thread");
    ui.press("enter");
    assert_eq!(ui.point(12).labels, ["relatorio", "thread"]);
    ui.press("ctrl-k b");
    ui.type_text("Pedido.Calcular");
    ui.press("enter");
    ui.click("Habilitar Pedido.Calcular");
    assert!(!ui.points().iter().any(|point| point.function.is_some() && point.enabled));
    let mut points = ui.points();
    assert_eq!(points[0].function.as_deref(), Some("Pedido.Calcular"));

    // There and back.
    let file = ui.home.join("pontos.json");
    let workspace = ui.workspace.clone();
    ui.with(|window, cx| {
        workspace.update(cx, |it, cx| it.export_breakpoints_to(file.clone(), window, cx));
    });
    ui.wait_until("o arquivo ser escrito", |_| {
        fs::read_to_string(&file).is_ok_and(|it| !it.is_empty())
    });
    ui.click("Excluir todos");
    assert!(ui.points().is_empty());
    ui.with(|window, cx| {
        workspace.update(cx, |it, cx| it.import_breakpoints_from(file, window, cx));
    });
    ui.wait_until("os pontos voltarem", |ui| ui.points().len() == 3);
    let mut back = ui.points();
    points.sort_by_key(|point| point.line);
    back.sort_by_key(|point| point.line);
    for (back, point) in back.iter_mut().zip(&points) {
        back.id = point.id;
        back.after = point.after;
    }
    assert_eq!(back, points);
    assert_eq!(ui.point(12).after, Some(ui.point(5).id));

    ui.fill("breakpoint-search", "relatorio");
    assert!(ui.shows("Habilitar Program.cs, linha 12"));
    assert!(!ui.shows("Habilitar Program.cs, linha 5"));
    ui.click("Excluir todos");
    assert!(ui.points().is_empty());
}
