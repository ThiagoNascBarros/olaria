//! "Recarga Dinâmica" with the debugger, on a real program (OLARIA-054).
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

use common::Ui;
use gpui_kit::Focusable as _;
use olaria::integrations::debugger::Debugger;

const PROGRAM: &str = r#"var forno = new Forno();
while (true)
{
    forno.Queimar();
    Thread.Sleep(200);
}

class Forno
{
    int voltas = 0;
    readonly List<string> pecas = ["vaso", "prato"];

    public void Queimar()
    {
        voltas++;
        var texto = "cru " + voltas;
        Console.WriteLine(texto);
    }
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

    fn value(&mut self, path: &str) -> Option<String> {
        let rows = self.read_debugger(Debugger::locals);
        rows.into_iter().find(|row| row.path == path).map(|row| row.variable.value)
    }

    /// Changes the file in the editor and saves it.
    fn change(&mut self, path: &Path, from: &str, to: &str) {
        let text = fs::read_to_string(path).unwrap();
        assert!(text.contains(from), "{text}");
        self.replace_text(&text.replace(from, to));
        self.press("ctrl-s");
        let path = path.to_path_buf();
        let to = to.to_owned();
        self.wait_until("salvar", |_| fs::read_to_string(&path).unwrap().contains(&to));
    }

    fn replace_text(&mut self, text: &str) {
        let editor =
            self.read_editor(|editor, cx| editor.active().unwrap().read(cx).editor().clone());
        let text = text.to_owned();
        self.with(|window, cx| {
            editor.focus_handle(cx).focus(window, cx);
            editor.update(cx, |editor, cx| editor.replace_all(text, window, cx));
        });
        self.settle();
    }

    /// Changes the text of the program until it applies: right after a start, `dotnet watch` does
    /// not see what is saved, and Olaria offers to restart. Returns the text in use.
    fn change_until_applied(&mut self, path: &Path, from: &str) -> String {
        let (mut now, before) = (from.to_owned(), self.applied());
        for (tries, text) in (0..).zip(["cozido", "queimado", "seco", "torrado", "assado"]) {
            // How long it takes to be ready depends on the machine.
            std::thread::sleep(Duration::from_secs(5 * tries));
            self.change(path, &format!("\"{now} \""), &format!("\"{text} \""));
            now = text.to_owned();
            let (since, mut is_told) = (Instant::now(), false);
            self.wait_until("a alteração ou o aviso", |ui| {
                // Only shows when the test fails.
                if since.elapsed() > Duration::from_secs(6) && !is_told {
                    is_told = true;
                    eprintln!("{}\n---\n{}", ui.terminal(), ui.output());
                }
                ui.applied() > before || ui.shows("Reiniciar")
            });
            if self.applied() > before {
                return now;
            }
            self.click("Reiniciar");
            self.wait_seconds(60, "o programa novo", |ui| {
                ui.terminal().contains(&format!("{text} 3"))
            });
        }
        panic!("nenhuma alteração valeu");
    }

    fn applied(&mut self) -> usize {
        self.output().matches("Recarga Dinâmica aplicada em").count()
    }
}

#[test]
#[ignore = "baixa o netcoredbg e usa o SDK do .NET"]
fn saving_changes_the_program_that_is_being_debugged() {
    let (mut ui, folder) = Ui::open_console(PROGRAM);
    let path = folder.join("Program.cs");
    let debugger = ui.read_editor(|editor, _| editor.debugger().clone());

    ui.press("alt-f10");
    ui.wait_seconds(120, "o programa rodar", |ui| ui.terminal().contains("cru 3"));

    // Running: the text changes, the count goes on and the breakpoint stops at the new code.
    let text = ui.change_until_applied(&path, "cru");
    let process = ui.read_debugger(|debugger| debugger.sessions()[0].process).unwrap();
    ui.wait_until("a alteração valer", |ui| ui.terminal().contains(&format!("{text} ")));
    assert!(!ui.terminal().contains(&format!("{text} 1\n")), "o programa reiniciou");
    std::thread::sleep(Duration::from_secs(1));
    ui.shot("550-recarga-aplicada");

    ui.change(&path, "        voltas++;\n", "        // Mais uma.\n        voltas++;\n");
    ui.wait_until("a segunda alteração", |ui| ui.applied() == 2);
    ui.with(|_, cx| debugger.update(cx, |it, cx| it.toggle_breakpoint(&path, 17, cx)));
    ui.wait_until("parar na linha certa", |ui| {
        ui.stop().is_some_and(|(name, line)| name.contains("Queimar") && line == 18)
    });
    ui.wait_until("os valores", |ui| ui.value("texto").is_some_and(|it| it.contains(&text)));
    ui.press("f10");
    ui.wait_until("o passo", |ui| ui.stop().is_some_and(|(_, line)| line == 19));

    // Stopped: it applies too, and the next call uses it.
    ui.change(&path, &format!("\"{text} \""), "\"esmaltado \"");
    ui.wait_until("a alteração com o programa parado", |ui| ui.applied() == 3);
    ui.wait_until("a faixa", |ui| ui.shows("Entendi"));
    ui.shot("552-alterado-parado");
    ui.press("f5");
    ui.wait_until("a próxima chamada", |ui| {
        ui.value("texto").is_some_and(|it| it.contains("esmaltado"))
    });
    ui.with(|_, cx| debugger.update(cx, |it, cx| it.toggle_breakpoint(&path, 17, cx)));
    ui.press("f5");

    // Without applying on save, it waits for the command.
    ui.act(olaria::actions::ToggleApplyOnSave);
    ui.change(&path, "\"esmaltado \"", "\"pintado \"");
    std::thread::sleep(Duration::from_secs(3));
    ui.settle();
    assert_eq!(ui.applied(), 3);
    ui.click("Recarga Dinâmica");
    ui.wait_until("aplicar com o botão", |ui| ui.applied() == 4);
    ui.wait_until("o texto novo", |ui| ui.terminal().contains("pintado "));
    assert_eq!(ui.read_debugger(|debugger| debugger.sessions()[0].process), Some(process));

    // What does not compile goes to the error list, and nothing changes.
    ui.change(&path, "\"pintado \"", "pintado");
    ui.wait_until("o erro", |ui| ui.output().contains("o código não compila"));
    ui.change(&path, "pintado", "\"pintado \"");

    // A change that needs another start.
    ui.change(&path, "class Forno\n", "class Forno : Exception\n");
    ui.wait_until("a pergunta", |ui| ui.shows("Reiniciar"));
    let shown = |ui: &mut Ui| {
        ui.read_editor(|editor, cx| format!("{:?}", editor.problems().read(cx).shown().rows))
    };
    ui.wait_until("o motivo na lista", |ui| shown(ui).contains("ENC0014"));
    ui.shot("551-edicao-rude");
    ui.click("Reiniciar");
    ui.wait_seconds(60, "outro processo", |ui| {
        ui.read_debugger(|debugger| debugger.sessions().first()?.process)
            .is_some_and(|new| new != process)
    });
    ui.wait_seconds(60, "o programa rodar de novo", |ui| {
        let text = ui.terminal();
        text.rsplit("Exited").next().is_some_and(|text| text.contains("pintado 2"))
    });
    let process = ui.read_debugger(|debugger| debugger.sessions()[0].process).unwrap();

    // The same with the program stopped, in the middle of a method.
    ui.with(|_, cx| debugger.update(cx, |it, cx| it.toggle_breakpoint(&path, 17, cx)));
    ui.wait_until("parar", |ui| ui.stop().is_some());
    ui.change(&path, "class Forno : Exception\n", "class Forno\n");
    ui.wait_until("a outra pergunta", |ui| ui.shows("Reiniciar"));
    ui.press("alt-f10");
    ui.wait_seconds(60, "parar no programa novo", |ui| {
        let new = ui.read_debugger(|debugger| debugger.sessions().first()?.process);
        new.is_some_and(|new| new != process) && ui.stop().is_some_and(|(_, line)| line == 18)
    });
    let process = ui.read_debugger(|debugger| debugger.sessions()[0].process).unwrap();
    ui.press("shift-f5");
    ui.wait_until("o fim", |_| !Path::new(&format!("/proc/{process}")).exists());
}
