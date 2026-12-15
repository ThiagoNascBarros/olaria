//! Encontrar, executar e depurar os testes da solução.

use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    path::PathBuf,
};

use gpui_kit::{AppContext as _, Context, Entity, Window};
use olaria_core::{
    dotnet::DotnetError,
    testing::{self, TestId, TestResult},
};

use super::{Workspace, notify_error, run::DotnetCommand};
use crate::views::editor::{EditorView, TestsEvent};

impl Workspace {
    /// Procura os testes outra vez. Chame quando o código em disco mudar.
    pub(super) fn discover_tests(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let solution = editor.read(cx).solution().clone();
        let tests = editor.read(cx).tests().downgrade();
        let discovering = cx.background_spawn(async move { testing::discover(&solution) });
        // Trocar a tarefa descarta a procura anterior, que já está velha.
        self.run.discovering = Some(cx.spawn(async move |_, cx| {
            let found = discovering.await;
            tests.update(cx, |tests, cx| tests.set_tests(found, cx)).ok();
        }));
    }

    pub(super) fn on_tests_event(
        &mut self,
        editor: &Entity<EditorView>,
        event: &TestsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TestsEvent::Run(tests) => self.run_tests(tests.clone(), false, window, cx),
            TestsEvent::Debug(tests) => self.run_tests(tests.clone(), true, window, cx),
            TestsEvent::Open(path, line) => {
                self.open_file(editor, path.clone(), Some((*line, 0)), window, cx);
            }
            TestsEvent::Selected => {
                editor.update(cx, |editor, cx| editor.show_test_result(window, cx));
            }
        }
    }

    pub(super) fn run_all_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let tests = editor.read(cx).tests().read(cx).tests();
        let tests: Vec<_> = tests.iter().map(|test| test.id.clone()).collect();
        self.run_tests(tests, false, window, cx);
    }

    fn run_tests(
        &mut self,
        wanted: Vec<TestId>,
        debug: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let is_running = editor.read(cx).tests().read(cx).is_running();
        if self.run.building.is_some() || is_running || wanted.is_empty() {
            return;
        }
        let debugger = editor.read(cx).debugger().clone();
        if debug && !debugger.read(cx).tool().is_installed() {
            self.run.task = Some(cx.spawn_in(window, async move |this, cx| {
                if Self::ensure_debugger(&this, &debugger, cx).await {
                    this.update_in(cx, |this, window, cx| this.run_tests(wanted, true, window, cx))
                        .ok();
                }
            }));
            return;
        }
        let panel = editor.read(cx).tests().clone();
        let chosen_ids: HashSet<&TestId> = wanted.iter().collect();
        let mut projects: BTreeMap<PathBuf, (usize, Vec<TestId>)> = BTreeMap::new();
        for test in panel.read(cx).tests() {
            let (total, chosen) = projects.entry(test.id.project.clone()).or_default();
            *total += 1;
            if chosen_ids.contains(&test.id) {
                chosen.push(test.id.clone());
            }
        }
        projects.retain(|_, (_, chosen)| !chosen.is_empty());
        let reports = match tempfile::tempdir() {
            Ok(reports) => reports,
            Err(error) => return notify_error(error.to_string(), window, cx),
        };
        let configuration = if editor.read(cx).run_choice().release { "Release" } else { "Debug" };
        let mut files = Vec::new();
        let mut commands = Vec::new();
        for (index, (project, (total, chosen))) in projects.into_iter().enumerate() {
            let report = reports.path().join(format!("{index}.trx"));
            let folder = project.parent().unwrap_or(&project).to_path_buf();
            files.push((report.clone(), project.clone()));
            let mut arguments: Vec<OsString> = vec!["test".into(), project.into_os_string()];
            arguments.extend(["-c", configuration, "-nologo", "-v", "minimal"].map(Into::into));
            let logger = format!("trx;LogFileName={}", report.display());
            arguments.extend(["--logger".into(), logger.into()]);
            if chosen.len() < total {
                arguments.extend(["--filter".into(), testing::filter(&chosen).into()]);
            }
            commands.push(DotnetCommand { arguments, folder });
        }
        self.stop_program(cx);
        let Some(running) = self.execute("Testando...", commands, debug, window, cx) else {
            return;
        };
        panel.update(cx, |panel, cx| panel.start(wanted, cx));
        self.run.testing = Some(cx.spawn_in(window, async move |this, cx| {
            let finished = running.await;
            let reading = cx.background_spawn(async move {
                let results = read_reports(&files);
                // Só agora a pasta com os relatórios pode ser apagada.
                drop(reports);
                results
            });
            let results = reading.await;
            let found = results.is_some();
            this.update_in(cx, |this, window, cx| {
                panel.update(cx, |panel, cx| panel.finish(results.unwrap_or_default(), cx));
                match finished {
                    Err(DotnetError::Cancelled) => this.log("Testes interrompidos.", cx),
                    // Com relatório, "falhou" quer dizer só que algum teste falhou.
                    Err(error) if !found => this.report_build_failure(&error, window, cx),
                    _ => {}
                }
            })
            .ok();
        }));
    }

    /// Liga o depurador ao processo de testes que está esperando por ele.
    pub(super) fn attach_to_tests(
        &mut self,
        process: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        self.run.has_stopped = false;
        editor.update(cx, |editor, cx| editor.set_debugging(true, window, cx));
        let debugger = editor.read(cx).debugger().clone();
        let started = debugger.update(cx, |debugger, cx| debugger.attach_to(process, cx));
        if let Err(error) = started {
            self.stop_program(cx);
            editor.update(cx, |editor, cx| editor.set_debugging(false, window, cx));
            notify_error(format!("Não foi possível iniciar o depurador: {error}"), window, cx);
        }
    }
}

/// `None` se nenhum relatório foi gerado, como quando o projeto não compila.
fn read_reports(files: &[(PathBuf, PathBuf)]) -> Option<Vec<TestResult>> {
    let mut results = None;
    for (file, project) in files {
        let Ok(text) = std::fs::read_to_string(file) else { continue };
        if let Ok(read) = testing::read_results(&text, project) {
            results.get_or_insert_with(Vec::new).extend(read);
        }
    }
    results
}
