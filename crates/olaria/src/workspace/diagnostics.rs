//! "Ferramentas de Diagnóstico" and "Criador de Perfil" (OLARIA-055).

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Div, Entity, InteractiveElement as _, Stateful,
    Task, WeakEntity, Window,
};
use olaria_core::{
    debug::visualize::Table,
    diagnostics::{
        cpu_profile::CpuProfile,
        source,
        tools::{Counting, Toolbox, Tracing},
    },
    dotnet::{Dotnet, msbuild},
    support::processes,
};

use super::{Workspace, notify_error, run::BuildKind};
use crate::{
    actions::{ShowDiagnostics, ShowProfiler},
    integrations::{debugger::Visual, diagnostics::report_file},
    views::editor::{EditorView, ProfilerEvent, ProfilerPanel, Recording, Stage},
};

const POLL: Duration = Duration::from_millis(500);
/// How many times to look for the program after `dotnet run`: 30 seconds.
const LOOKS: usize = 300;
const LOOK_INTERVAL: Duration = Duration::from_millis(100);

/// The recording in progress.
#[derive(Default)]
pub(super) struct Profiling {
    stop: Option<async_channel::Sender<()>>,
    _task: Option<Task<()>>,
}

/// What is recording a program.
struct Recorder {
    process: i64,
    tracing: Option<Tracing>,
    counting: Option<Counting>,
    file: PathBuf,
}

impl Recorder {
    fn start(
        (toolbox, dotnet): &(Toolbox, Dotnet),
        process: i64,
        recording: &Recording,
        folder: &Path,
    ) -> Result<Self, String> {
        let file = report_file(folder, "cpu", "speedscope.json")?;
        let failed = |error: std::io::Error| error.to_string();
        let tracing = recording.cpu.then(|| toolbox.trace(dotnet, process, &file));
        let counting = recording.counters.then(|| toolbox.count(dotnet, process));
        Ok(Self {
            process,
            tracing: tracing.transpose().map_err(failed)?,
            counting: counting.transpose().map_err(failed)?,
            file,
        })
    }

    /// Whether the program ended by itself.
    fn is_over(&mut self) -> bool {
        self.tracing.as_mut().is_some_and(Tracing::is_over) || !processes::is_running(self.process)
    }

    fn finish(self) -> Result<Option<(CpuProfile, PathBuf)>, String> {
        let Some(tracing) = self.tracing else { return Ok(None) };
        Ok(Some((tracing.finish()?, self.file)))
    }
}

impl Workspace {
    pub(super) fn diagnostics_actions(
        root: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        root.on_action(cx.listener(|this, _: &ShowDiagnostics, window, cx| {
            if let Some(editor) = this.editor().cloned() {
                editor.update(cx, |editor, cx| editor.show_diagnostics(window, cx));
            }
        }))
        .on_action(cx.listener(|this, _: &ShowProfiler, window, cx| {
            if let Some(editor) = this.editor().cloned() {
                editor.update(cx, |editor, cx| _ = editor.show_profiler(window, cx));
            }
        }))
    }

    pub(super) fn on_profiler_event(
        &mut self,
        panel: &Entity<ProfilerPanel>,
        event: &ProfilerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ProfilerEvent::Start(recording) => {
                self.start_profile(panel, recording.clone(), window, cx);
            }
            ProfilerEvent::Stop => {
                if let Some(stop) = &self.profiling.stop {
                    stop.try_send(()).ok();
                }
            }
            ProfilerEvent::ShowCode(function) => self.show_function(function.clone(), window, cx),
        }
    }

    fn start_profile(
        &mut self,
        panel: &Entity<ProfilerPanel>,
        recording: Recording,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let diagnostics = editor.read(cx).diagnostics().read(cx);
        let (tools, folder) = (diagnostics.toolbox(), diagnostics.folder().to_path_buf());
        let finding = match &recording.process {
            Some(process) => Task::ready(Ok(i64::from(process.id))),
            None => match self.start_for_profile(window, cx) {
                Some(finding) => finding,
                None => return,
            },
        };
        panel.update(cx, |panel, cx| panel.set_stage(Stage::Starting, cx));
        let (sender, stop) = async_channel::bounded(1);
        let panel = panel.downgrade();
        let task = cx.spawn_in(window, async move |_, cx| {
            let recorder = finding.await.and_then(|process| {
                Recorder::start(&tools, process, &recording, &folder)
                    .map_err(|error| format!("Não foi possível iniciar a coleta: {error}"))
            });
            let result = match recorder {
                Ok(recorder) => Self::record(&panel, recorder, stop, cx).await,
                Err(error) => Err(error),
            };
            panel
                .update(cx, |panel, cx| match result {
                    Ok(report) => panel.set_stage(Stage::Report(report), cx),
                    Err(error) => panel.fail(error, cx),
                })
                .ok();
        });
        self.profiling = Profiling { stop: Some(sender), _task: Some(task) };
    }

    /// Records until someone stops it or the program ends.
    async fn record(
        panel: &WeakEntity<ProfilerPanel>,
        mut recorder: Recorder,
        stop: async_channel::Receiver<()>,
        cx: &mut AsyncWindowContext,
    ) -> Result<Option<(CpuProfile, PathBuf)>, String> {
        let since = Instant::now();
        panel.update(cx, |panel, cx| panel.set_stage(Stage::Recording(since), cx)).ok();
        while stop.try_recv().is_err() && !recorder.is_over() {
            cx.background_executor().timer(POLL).await;
            let text = recorder.counting.as_mut().map(Counting::read).unwrap_or_default();
            if panel.update(cx, |panel, cx| panel.read_counters(&text, cx)).is_err() {
                break;
            }
        }
        panel.update(cx, |panel, cx| panel.set_stage(Stage::Reading, cx)).ok();
        let finishing = cx.background_spawn(async move { recorder.finish() });
        finishing.await.map_err(|error| format!("Não foi possível ler o perfil: {error}"))
    }

    /// Builds and starts the startup project without the debugger. Gives its process.
    fn start_for_profile(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<i64, String>>> {
        let starting = self.startup_choice(window, cx)?.into_iter().next()?;
        if self.run.building.is_some() {
            notify_error("Espere a compilação terminar.", window, cx);
            return None;
        }
        self.stop_program(cx);
        let project = starting.project.clone();
        let building =
            self.build_all(BuildKind::Build, std::slice::from_ref(&project), window, cx)?;
        let (dotnet, config) = (self.dotnet.clone(), self.project_config(&project, cx));
        Some(cx.spawn_in(window, async move |this, cx| {
            if !building.await {
                return Err("O projeto não compila. Veja a Lista de erros.".to_owned());
            }
            let asking = cx.background_spawn(async move {
                msbuild::target_path(&dotnet, &project, &config).map_err(|error| error.to_string())
            });
            let target = asking.await?;
            let assembly = target.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let is_it = |process: &processes::Process| process.assembly.as_ref() == Some(&assembly);
            let before: HashSet<_> =
                processes::list().into_iter().filter(is_it).map(|process| process.id).collect();
            let started = this.update_in(cx, |this, window, cx| {
                this.run_without_debugging(&starting, false, window, cx);
            });
            started.map_err(|error| error.to_string())?;
            for _ in 0..LOOKS {
                cx.background_executor().timer(LOOK_INTERVAL).await;
                let mut found = processes::list().into_iter().filter(is_it);
                if let Some(process) = found.find(|process| !before.contains(&process.id)) {
                    return Ok(process.id.into());
                }
            }
            Err("O programa terminou antes de começar a coleta.".to_owned())
        }))
    }

    /// The code of a function of the report.
    fn show_function(&mut self, function: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let root = editor.read(cx).solution().root.clone();
        let finding = cx.background_spawn({
            let function = function.clone();
            async move { source::find(&function, &source::code_files(&root)) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = finding.await;
            this.update_in(cx, |this, window, cx| match found {
                Some((path, line)) => {
                    this.open_file(&editor, path, Some((line, 0)), window, cx);
                }
                None => editor.update(cx, |editor, cx| {
                    editor.set_note(format!("{function} não está nesta solução"), cx);
                }),
            })
            .ok();
        })
        .detach();
    }

    /// Opens a report of these tools in the window that reads it. `false`: it is not one.
    pub(super) fn show_report(
        &mut self,
        editor: &Entity<EditorView>,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let is_snapshot = name.ends_with(".gcdump");
        if !is_snapshot && !name.ends_with(".speedscope.json") {
            return false;
        }
        let (toolbox, dotnet) = editor.read(cx).diagnostics().read(cx).toolbox();
        if is_snapshot && !toolbox.is_installed() {
            let message = "Instale as ferramentas em Depurar › Janelas › Ferramentas de \
                           Diagnóstico para abrir instantâneos.";
            notify_error(message, window, cx);
            return true;
        }
        let (editor, path) = (editor.downgrade(), path.to_path_buf());
        cx.spawn_in(window, async move |_, cx| {
            let failed = if is_snapshot {
                let reading =
                    cx.background_spawn(async move { toolbox.read_snapshot(&dotnet, &path) });
                match reading.await {
                    Ok(snapshot) => {
                        let row = |it: olaria_core::diagnostics::heap::TypeUsage| {
                            vec![it.name, it.count.to_string(), it.bytes.to_string()]
                        };
                        let columns = ["Tipo", "Contagem", "Bytes"].map(str::to_owned).to_vec();
                        let rows = snapshot.types.into_iter().map(row).collect();
                        let table = Visual::Table(Table { columns, rows }, false);
                        let title = name.into();
                        editor
                            .update_in(cx, |editor, window, cx| {
                                editor.show_visualizer(title, table, window, cx);
                            })
                            .ok();
                        None
                    }
                    Err(error) => Some(error),
                }
            } else {
                let file = path.clone();
                let reading = cx.background_spawn(async move { read_profile(&file) });
                match reading.await {
                    Ok(profile) => {
                        editor
                            .update_in(cx, |editor, window, cx| {
                                editor.show_profile(profile, path, window, cx);
                            })
                            .ok();
                        None
                    }
                    Err(error) => Some(error),
                }
            };
            if let Some(error) = failed {
                let message = format!("Não foi possível abrir o relatório: {error}");
                cx.update(|window, cx| notify_error(message, window, cx)).ok();
            }
        })
        .detach();
        true
    }
}

fn read_profile(path: &Path) -> Result<CpuProfile, String> {
    CpuProfile::parse(&std::fs::read_to_string(path).map_err(|error| error.to_string())?)
}
