//! "Ferramentas de Diagnóstico" and "Criador de Perfil", on a real program (OLARIA-055).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]

mod common;

use std::{fs, os::unix::fs::PermissionsExt as _};

use common::Ui;
use olaria::{
    actions::{Debug, ShowDiagnostics, ShowProfiler, Stop},
    integrations::diagnostics::{Diagnostics, Tools},
    views::editor::{EditorEvent, Stage},
};

use olaria_core::dotnet::Dotnet;

const PROGRAM: &str = r#"var forno = new Forno();
Console.WriteLine("aceso");
while (true)
{
    forno.Guardar();
    forno.Lento(60_000_000);
    Thread.Sleep(100);
}

class Forno
{
    readonly List<byte[]> pecas = [];
    double calor;

    public void Guardar()
    {
        pecas.Add(new byte[200_000]);
    }

    public void Lento(int voltas)
    {
        for (var i = 1; i < voltas; i++)
        {
            calor += Math.Sqrt(i) / i;
        }
    }
}
"#;

impl Ui {
    fn read_diagnostics<T>(&mut self, read: impl FnOnce(&Diagnostics) -> T) -> T {
        self.read_editor(|editor, cx| read(editor.diagnostics().read(cx)))
    }

    fn tools(&mut self) -> Tools {
        self.read_diagnostics(|it| it.tools().clone())
    }

    fn snapshots(&mut self) -> usize {
        self.read_diagnostics(|it| it.measures().map_or(0, |it| it.snapshots.len()))
    }

    /// Whether some counter with this label has a value above zero.
    fn counts(&mut self, label: &str) -> bool {
        self.read_diagnostics(|it| {
            let rows = it.measures().map(|it| it.counters.rows()).unwrap_or_default();
            rows.iter().any(|(name, value)| {
                name.contains(label) && !["0", "0,0"].contains(&value.as_str())
            })
        })
    }
}

#[test]
#[ignore = "baixa o netcoredbg e as ferramentas do .NET"]
fn measures_a_program_and_finds_what_is_slow() {
    let (mut ui, folder) = Ui::open_console(PROGRAM);

    // While debugging: the charts need no tool.
    ui.act(Debug);
    ui.wait_seconds(120, "o programa rodar", |ui| ui.terminal().contains("aceso"));
    ui.act(ShowDiagnostics);
    ui.wait_seconds(30, "as medidas", |ui| {
        ui.read_diagnostics(|it| {
            it.measures().is_some_and(|it| {
                let last = it.samples.last().map(|(_, sample)| *sample).unwrap_or_default();
                it.samples.len() > 6 && last.memory > 10_000_000 && last.cpu > 1.
            })
        })
    });
    if ui.tools() != Tools::Ready {
        ui.click("Instalar");
        ui.wait_until("o progresso", |ui| ui.shows("tools-notice") || ui.tools() == Tools::Ready);
    }
    ui.wait_seconds(240, "as ferramentas", |ui| {
        let tools = ui.tools();
        assert!(!matches!(tools, Tools::Failed(_)), "{tools:?}");
        tools == Tools::Ready
    });
    ui.wait_seconds(60, "a memória nos contadores", |ui| ui.counts("heap"));
    ui.shot("560-ferramentas-de-diagnostico");
    ui.click("Contadores");
    ui.wait_seconds(30, "a CPU nos contadores", |ui| ui.counts("CPU"));
    ui.shot("563-contadores");

    // What a loop keeps is on the top of the difference.
    ui.click("Uso de Memória");
    ui.click("Tirar instantâneo");
    ui.wait_seconds(60, "o primeiro instantâneo", |ui| ui.snapshots() == 1);
    std::thread::sleep(std::time::Duration::from_secs(3));
    ui.click("Tirar instantâneo");
    ui.wait_seconds(60, "o segundo instantâneo", |ui| ui.snapshots() == 2);
    let grown = ui.read_diagnostics(|it| {
        let taken = &it.measures().unwrap().snapshots;
        taken[1].snapshot.growth_since(&taken[0].snapshot).swap_remove(0)
    });
    assert!(grown.name.contains("Byte[]"), "{grown:?}");
    assert!(grown.bytes > 1_000_000, "{grown:?}");
    ui.shot("561-instantaneos-diferenca");
    ui.act(Stop);
    ui.wait_until("terminar", |ui| {
        ui.read_diagnostics(|it| it.measures().is_some_and(|it| it.is_over))
    });

    // Without the debugger: where the time goes.
    ui.act(ShowProfiler);
    let editor = ui.with({
        let workspace = ui.workspace.clone();
        move |_, cx| workspace.read(cx).editor().unwrap().clone()
    });
    let profiler =
        ui.with(|window, cx| editor.update(cx, |editor, cx| editor.show_profiler(window, cx)));
    ui.click("Contadores .NET");
    ui.click("Iniciar coleta");
    ui.wait_seconds(120, "a coleta", |ui| {
        ui.with(|_, cx| matches!(profiler.read(cx).stage(), Stage::Recording(_)))
    });
    std::thread::sleep(std::time::Duration::from_secs(4));
    ui.click("Parar coleta");
    ui.wait_seconds(120, "o relatório", |ui| {
        ui.with(|_, cx| matches!(profiler.read(cx).stage(), Stage::Report(_)))
    });
    let (slowest, share, path) = ui.with(|_, cx| match profiler.read(cx).stage() {
        Stage::Report(Some((profile, path))) => {
            let slowest = &profile.functions[0];
            (slowest.name.clone(), profile.share(slowest.own), path.clone())
        }
        _ => unreachable!(),
    });
    assert!(slowest.contains("Forno.Lento") && share > 50., "{slowest}: {share}");
    ui.wait_until("o caminho crítico", |ui| {
        ui.shows(&format!("Chamada {slowest}, caminho crítico"))
    });
    ui.shot("562-perfil-cpu");
    ui.act(Stop);

    // The code of the slow function, and the report again from its file.
    ui.double_click(&format!("Função {slowest}"));
    ui.wait_until("o código", |ui| {
        ui.read_editor(|editor, cx| {
            let editor = editor.active().map(|panel| panel.read(cx).editor().clone());
            editor.is_some_and(|editor| editor.read(cx).cursor_position().line == 19)
        })
    });
    assert_eq!(fs::read_to_string(folder.join(".olaria/diagnostics/.gitignore")).unwrap(), "*\n");
    ui.with(|_, cx| profiler.update(cx, |panel, cx| panel.set_stage(Stage::Choosing, cx)));
    ui.with(|_, cx| editor.update(cx, |_, cx| cx.emit(EditorEvent::OpenFile(path))));
    ui.wait_until("reabrir", |ui| {
        ui.with(|_, cx| matches!(profiler.read(cx).stage(), Stage::Report(Some(_))))
    });
}

#[test]
fn says_that_the_tools_could_not_be_downloaded() {
    let mut ui = Ui::with_dotnet(|dir| {
        let path = dir.join("dotnet");
        let script = "#!/bin/sh\necho 'error NU1301: sem acesso ao api.nuget.org'\nexit 1\n";
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        Dotnet::new(path)
    });
    let folder = ui.home.join("Loja");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("Loja.csproj"), "<Project Sdk=\"Microsoft.NET.Sdk\" />").unwrap();
    ui.open_solution(folder.join("Loja.csproj"));

    ui.act(ShowDiagnostics);
    ui.click("Instalar");
    ui.wait_until("a mensagem", |ui| matches!(ui.tools(), Tools::Failed(_)));
    let Tools::Failed(message) = ui.tools() else { unreachable!() };
    assert!(message.contains("api.nuget.org"), "{message}");
    ui.wait_until("tentar de novo", |ui| ui.shows("Tentar de novo"));

    // The profiler needs them too, and says so.
    ui.act(ShowProfiler);
    ui.click("Iniciar coleta");
    let editor = ui.workspace.clone();
    let is_choosing = ui.with(|window, cx| {
        let editor = editor.read(cx).editor().unwrap().clone();
        let panel = editor.update(cx, |editor, cx| editor.show_profiler(window, cx));
        matches!(panel.read(cx).stage(), Stage::Choosing)
    });
    assert!(is_choosing);
}
