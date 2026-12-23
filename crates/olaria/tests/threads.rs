//! Threads, parallel stacks and modules (OLARIA-053).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use common::Ui;
use olaria::{integrations::debugger::Debugger, views::editor::EditorView};

const PROGRAM: &str = r#"var fila = new Fila();
for (var numero = 1; numero <= 4; numero++)
{
    var pedido = numero;
    new Thread(() => fila.Processar(pedido)) { Name = $"Forno {numero}" }.Start();
}
fila.Conferir();

class Fila
{
    private readonly CountdownEvent _prontos = new(4);
    private readonly ManualResetEventSlim _pausa = new();

    public void Processar(int pedido)
    {
        var tijolos = pedido * 100;
        if (pedido < 4) Assar(tijolos); else Esfriar();
    }

    private void Assar(int tijolos)
    {
        _prontos.Signal();
        _pausa.Wait();
        Console.WriteLine(tijolos);
    }

    private void Esfriar()
    {
        _prontos.Signal();
        _pausa.Wait();
    }

    public void Conferir()
    {
        _prontos.Wait();
        Thread.Sleep(200);
        Console.WriteLine("todos prontos");
        _pausa.Set();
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

    /// Thread, call and line, 1-based, in the panels.
    fn place(&mut self) -> Option<(String, String, u32)> {
        self.debugger(|debugger| {
            let stopped = debugger.stopped()?;
            let (_, id) = debugger.current_thread()?;
            let threads = debugger.session()?.threads();
            let name = threads.iter().find(|thread| thread.id == id)?.name.clone();
            let frame = stopped.frames.get(stopped.frame)?;
            Some((name, frame.name.clone(), frame.source.as_ref()?.1 + 1))
        })
    }

    fn has_local(&mut self, name: &str, value: &str) -> bool {
        let rows = self.debugger(Debugger::locals);
        rows.iter().any(|row| row.path == name && row.variable.value == value)
    }

    /// The accessible name of a row of "Threads".
    fn thread_row(&mut self, name: &str) -> String {
        self.debugger(|debugger| {
            let threads = debugger.session().unwrap().threads();
            let thread = threads.iter().find(|thread| thread.name == name).unwrap();
            format!("Thread {} {}: {}", thread.id, thread.name, thread.place())
        })
    }
}

#[test]
#[ignore = "baixa o netcoredbg e usa o SDK do .NET"]
fn shows_every_thread_and_what_they_share() {
    let (mut ui, folder) = Ui::open_console(PROGRAM);
    let path = folder.join("Program.cs");
    let debugger = ui.editor(|editor, _| editor.debugger().clone());
    ui.with(|_, cx| debugger.update(cx, |it, cx| it.toggle_breakpoint(&path, 36, cx)));
    ui.press("f5");
    ui.wait_until("parar no ponto", |ui| {
        ui.place() == Some(("Main Thread".into(), "Fila.Conferir()".into(), 37))
    });

    ui.press("ctrl-alt-h");
    let is_ready = |ui: &mut Ui| {
        let threads = ui.debugger(|debugger| debugger.session().unwrap().threads().to_vec());
        threads.iter().filter(|thread| thread.place().starts_with("Fila.Assar()")).count() == 3
    };
    ui.wait_until("as pilhas chegarem", is_ready);
    let row = ui.thread_row("Forno 2");
    ui.shot("540-threads");
    ui.double_click(&row);
    ui.wait_until("as variáveis da thread", |ui| ui.has_local("tijolos", "200"));
    assert_eq!(ui.place(), Some(("Forno 2".into(), "Fila.Assar()".into(), 23)));

    // Only the marked ones.
    let number = row.split(' ').nth(1).unwrap().to_owned();
    ui.click(&format!("Sinalizar {number}"));
    ui.click("Só sinalizadas");
    assert!(ui.shows(&row));
    let other = ui.thread_row("Forno 1");
    assert!(!ui.shows(&other));

    ui.press("ctrl-shift-d s");
    assert!(ui.shows("Fila.Assar(), 3 threads"));
    ui.shot("541-pilhas-paralelas");
    ui.double_click("Fila.Processar(), 4 threads");
    // The thread stays, at the call that was chosen.
    ui.wait_until("ir para a chamada", |ui| {
        ui.place() == Some(("Forno 2".into(), "Fila.Processar()".into(), 17))
    });
    ui.wait_until("as variáveis da chamada", |ui| ui.has_local("pedido", "2"));

    ui.press("ctrl-alt-u");
    ui.wait_until("os módulos", |ui| ui.shows("Módulo Loja.dll"));
    ui.fill("module-search", "loja");
    assert!(!ui.shows("Módulo System.Runtime.dll"));
    ui.fill("module-search", "s");
    ui.shot("542-modulos");

    ui.click("Thread");
    let main = ui.debugger(|debugger| {
        let key = debugger.current_thread().unwrap().0;
        let threads = debugger.session().unwrap().threads();
        let id = threads.iter().find(|it| it.name == "Main Thread").unwrap().id;
        debugger.thread_label((key, id)).to_string()
    });
    ui.click(&main);
    ui.wait_until("voltar à principal", |ui| {
        ui.place() == Some(("Main Thread".into(), "Fila.Conferir()".into(), 37))
    });
    ui.press("f5");
    ui.wait_until("o programa terminar", |ui| !ui.debugger(Debugger::is_active));
}
