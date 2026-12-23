//! Looking at values while debugging: DataTips, "Automáticos", "Locais", "Imediata" and the
//! visualizers (OLARIA-049).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use common::Ui;
use gpui_kit::{
    Pixels, Point,
    test::{TestEventExt as _, TestWindowExt as _},
};
use olaria::{
    integrations::debugger::{Debugger, Tree},
    views::editor::EditorView,
};

const PROGRAM: &str = r#"var pedido = new Pedido(7) { Cliente = "Ana" };
pedido.Itens.Add(new Item("Tijolo", 2.5m));
pedido.Itens.Add(new Item("Telha", 10m));
var json = "{\"cliente\":\"Ana\",\"itens\":[1,2]}";
var total = 1;
var nome = "Ana";
total = pedido.Itens.Count;
total = total + pedido.Id;
Console.WriteLine($"{nome}: {total}");
Console.WriteLine(json);

class Pedido(int id)
{
    public int Id { get; set; } = id;
    public string Cliente { get; set; } = "";
    public List<Item> Itens { get; } = new();
    public int ComDesconto(int menos) => Id - menos;
}

record Item(string Nome, decimal Preco);
"#;

impl Ui {
    fn editor<R>(&mut self, read: impl FnOnce(&EditorView, &gpui_kit::App) -> R) -> R {
        let workspace = self.workspace.clone();
        self.with(|_, cx| read(workspace.read(cx).editor().unwrap().read(cx), cx))
    }

    fn debugger<R>(&mut self, read: impl FnOnce(&Debugger) -> R) -> R {
        self.editor(|editor, cx| read(editor.debugger().read(cx)))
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

    fn value(&mut self, tree: Tree, path: &str) -> Option<String> {
        self.debugger(|debugger| {
            let mut rows = debugger.rows(tree).into_iter();
            rows.find(|row| row.path == path).map(|row| row.variable.value)
        })
    }

    /// Where a text of the program is on the screen.
    fn place_of(&mut self, text: &str, line: usize) -> Point<Pixels> {
        self.editor(|editor, cx| {
            let state = editor.active().unwrap().read(cx).editor().read(cx);
            let source = state.text().to_string();
            let start: usize = source.split_inclusive('\n').take(line - 1).map(str::len).sum();
            let at = start + source[start..].find(text).unwrap();
            state.range_to_bounds(&(at..at + text.len())).unwrap().center()
        })
    }

    /// Rests the mouse on a text of the program until its DataTip shows.
    fn point_at(&mut self, text: &str, line: usize) {
        let place = self.place_of(text, line);
        self.with(|window, cx| window.pointer_move(place, None, cx));
        self.wait_until("o DataTip aparecer", |ui| ui.shows("DataTip"));
    }

    fn change(&mut self, row: &str, value: &str) {
        self.double_click(row);
        self.with(|window, cx| {
            window.press("ctrl-a", cx);
            window.input(value, cx);
            window.press("enter", cx);
        });
        self.settle();
    }

    fn evaluate(&mut self, text: &str) {
        self.with(|window, cx| window.input(text, cx));
        self.press("enter");
        self.wait_until("a Imediata responder", |ui| {
            ui.debugger(|debugger| debugger.immediate().iter().all(|line| line.result.is_some()))
        });
    }

    fn answer(&mut self) -> String {
        self.debugger(|debugger| debugger.immediate().last().unwrap().result.clone().unwrap().value)
    }
}

#[test]
#[ignore = "baixa o netcoredbg e usa o SDK do .NET"]
fn inspects_changes_and_visualizes_values() {
    let (mut ui, _) = Ui::open_console(PROGRAM);
    ui.press("ctrl-home");
    for _ in 1..7 {
        ui.press("down");
    }
    ui.press("f9");
    ui.press("f5");
    ui.wait_line(7);

    // "Automáticos": this line and the one before it.
    ui.press("ctrl-alt-v a");
    ui.wait_until("os automáticos chegarem", |ui| {
        ui.value(Tree::Autos, "nome").as_deref() == Some("\"Ana\"")
            && ui.value(Tree::Autos, "total").as_deref() == Some("1")
    });
    assert_eq!(ui.value(Tree::Autos, "json"), None);
    ui.press("f10");
    ui.wait_line(8);
    ui.wait_until("o total mudar", |ui| ui.value(Tree::Autos, "total").as_deref() == Some("2"));
    let changed: Vec<_> = ui.debugger(|debugger| {
        let rows = debugger.autos().into_iter().filter(|row| row.changed);
        rows.map(|row| row.path).collect()
    });
    assert_eq!(changed, ["total"]);
    ui.shot("503-automaticos");

    // The DataTip opens under the mouse, expands and stays when fixed.
    ui.point_at("pedido", 8);
    ui.click("Expandir Dica pedido");
    ui.wait_until("os campos chegarem", |ui| ui.shows("Dica pedido.Cliente: \"Ana\""));
    ui.shot("500-datatip");
    ui.click("Fixar DataTip");
    assert!(!ui.shows("DataTip"));
    assert!(ui.shows("Fixado: pedido"));
    ui.point_at("Id", 8);
    assert!(ui.shows("Dica pedido.Id: 7"));
    ui.click("Fixar DataTip");
    ui.click("Comentar pedido.Id");
    ui.with(|window, cx| window.input("soma no total", cx));
    ui.press("enter");
    ui.park_pointer();
    ui.shot("501-datatip-fixado");

    // "Locais": a value of each kind, changed in place.
    ui.press("ctrl-alt-v l");
    ui.wait_until("as variáveis chegarem", |ui| ui.shows("nome: \"Ana\""));
    ui.change("nome: \"Ana\"", "\"Bruno\"");
    ui.wait_until("o nome mudar", |ui| ui.shows("nome: \"Bruno\""));
    ui.change("total: 2", "x");
    ui.wait_until("explicar o erro", |ui| {
        ui.shows("variable-error") || ui.shows("O nome 'x' não existe no contexto atual")
    });
    ui.press("escape");
    ui.change("total: 2", "40");
    ui.wait_until("o total mudar", |ui| ui.shows("total: 40"));

    // "Imediata": expressions, calls and assignments, with the history.
    ui.press("ctrl-alt-i");
    ui.evaluate("pedido.Itens.Count * 2");
    assert_eq!(ui.answer(), "4");
    ui.evaluate("? pedido.ComDesconto(2)");
    assert_eq!(ui.answer(), "5");
    ui.evaluate("abc");
    assert_eq!(ui.answer(), "O nome 'abc' não existe no contexto atual");
    ui.evaluate("pedido.Id = 9");
    assert_eq!(ui.answer(), "9");
    ui.evaluate("pedido");
    ui.click("Expandir Imediata pedido");
    ui.wait_until("os campos chegarem", |ui| ui.shows("Imediata pedido.Cliente: \"Ana\""));
    ui.wait_until("o fixado acompanhar", |ui| ui.shows("Fixado pedido.Id: 9"));
    ui.shot("502-imediata");
    ui.press("up");
    ui.press("up");
    ui.press("enter");
    ui.wait_until("repetir a de antes", |ui| {
        ui.debugger(|debugger| debugger.immediate().last().unwrap().text == "pedido.Id = 9")
    });
    ui.press("ctrl-l");
    assert!(ui.debugger(|debugger| debugger.immediate().is_empty()));

    // The visualizers open as tabs.
    ui.press("ctrl-alt-v l");
    ui.click("Expandir pedido");
    ui.wait_until("os campos chegarem", |ui| ui.shows("Visualizar pedido.Itens"));
    ui.click("Visualizar pedido.Itens");
    ui.wait_until("a tabela abrir", |ui| ui.shows("Item 1: Telha, 10"));
    ui.shot("505-visualizador-tabela");
    ui.fill("visualizer-filter", "tij");
    assert!(ui.shows("Item 0: Tijolo, 2.5") && !ui.shows("Item 1: Telha, 10"));
    ui.click("Visualizar json");
    ui.wait_until("o texto abrir", |ui| ui.editor(|editor, _| editor.visualizers().len()) == 2);
    let text = ui.editor(|editor, cx| editor.visualizers()[1].read(cx).text(cx));
    assert!(text.starts_with("{\n  \"cliente\": \"Ana\","), "{text}");
    ui.shot("504-visualizador-json");

    // The program uses the new values. What was fixed stays, and comes back with the solution.
    ui.press("f5");
    ui.wait_until("encerrar", |ui| !ui.debugger(Debugger::is_active));
    assert!(ui.terminal().contains("Bruno: 49"), "{}", ui.terminal());
    ui.wait_until("guardar os fixados", |ui| ui.saved_sessions().contains("soma no total"));
}

#[test]
fn pinned_tips_follow_the_code_and_the_windows_open_without_debugging() {
    let mut ui = Ui::new();
    std::fs::write(ui.home.join("Loja.csproj"), "<Project/>").unwrap();
    std::fs::write(ui.home.join("Program.cs"), PROGRAM).unwrap();
    ui.open_solution(ui.home.join("Loja.csproj"));
    ui.double_click("Program.cs");
    let tip = olaria_core::debug::eval::PinnedTip {
        path: ui.home.join("Program.cs"),
        line: 7,
        expression: "pedido.Id".into(),
        comment: "soma".into(),
    };
    let workspace = ui.workspace.clone();
    ui.with(|_, cx| {
        let debugger = workspace.read(cx).editor().unwrap().read(cx).debugger().clone();
        debugger.update(cx, |debugger, cx| debugger.set_pins(vec![tip], cx));
    });
    ui.settle();
    assert!(ui.shows("Fixado: pedido.Id"));
    ui.press("ctrl-home");
    ui.press("enter");
    let line = |ui: &mut Ui| ui.debugger(|debugger| debugger.pins()[0].tip.line);
    assert_eq!(line(&mut ui), 8);
    ui.wait_until("a sessão ser guardada", |ui| ui.saved_sessions().contains("\"soma\""));
    let mut ui = ui.crash_and_reopen();
    ui.open_solution(ui.home.join("Loja.csproj"));
    assert_eq!(line(&mut ui), 8);
    ui.click("Desafixar pedido.Id");
    assert!(ui.debugger(|debugger| debugger.pins().is_empty()));

    // Shift+F9 watches the word at the cursor.
    ui.press("ctrl-home");
    ui.press("down");
    ui.press("ctrl-right");
    ui.press("ctrl-right");
    ui.press("shift-f9");
    assert_eq!(ui.debugger(|debugger| debugger.watched()[0].path.clone()), "pedido");
    ui.press("ctrl-alt-i");
    ui.evaluate("1 + 1");
    assert_eq!(ui.answer(), "O programa precisa estar parado");
}
