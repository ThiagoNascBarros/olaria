//! Tela do editor: soluções, documentos em abas, saída e barra de status.

mod debug;
mod document;
mod explorer;
mod find;
mod git;
mod output;
mod packages;
mod problems;
mod response;
mod terminal;
mod tests;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use gpui_kit::{
    Action, App, AppContext as _, Context, Entity, EventEmitter, Focusable as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Side, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{DockArea, DockLayout, DockPlacement, DockSkin, PanelId, PanelStyle, panel_handle},
        h_flex,
        input::{Redo, Undo},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::{
    config::{
        session::RunChoice,
        settings::{AutoSave, Settings},
    },
    dotnet::{
        Dotnet,
        solution::{DirEntry, Project, Solution},
    },
    editing::{
        document::Document,
        editorconfig::EditorStyle,
        search::{SearchQuery, SearchResults},
    },
    vcs::git::{Branch, Commit, Status},
};

pub use debug::{DebugPanel, DebugPanelKind, OpenBreakpoint};
pub use document::{ConflictChoice, DocumentEvent, DocumentPanel, SaveProblem};
pub use explorer::{ExplorerEvent, ExplorerPanel};
pub use find::{FindEvent, FindPanel};
pub use git::{DiffPanel, DiffSource, GitEvent, GitPanel, HistoryPanel};
pub use output::OutputPanel;
pub use packages::{PackagesEvent, PackagesPanel};
pub use problems::{OpenProblem, ProblemsPanel};
pub use response::ResponsePanel;
pub use terminal::{TerminalCommand, TerminalEvent, TerminalPanel};
pub use tests::{TestResultPanel, TestsEvent, TestsPanel};

use crate::{
    actions::{
        Debug, Pause, RunOutside, Save, SaveAll, SetEditorZoom, StepInto, StepOut, StepOver, Stop,
        Watch,
    },
    assets::AppIcon,
    debugger::Debugger,
    language::{FileEdits, OpenTexts},
    theme::{EDITOR_ZOOMS, accents, ui, ui_px},
};

#[derive(Debug, Clone)]
pub enum EditorEvent {
    LoadDir(PathBuf),
    OpenFile(PathBuf),
    OpenAt(PathBuf, (u32, u32)),
    Search(SearchQuery),
    CloseRequested(Entity<DocumentPanel>),
    ApplyEdits(FileEdits, OpenTexts),
    Terminal(Entity<TerminalPanel>, TerminalEvent),
    Log(String),
    Tests(TestsEvent),
    Git(GitEvent),
    Edited(Entity<DocumentPanel>),
    /// O usuário foi para outra aba.
    Left(Entity<DocumentPanel>),
    ResolveSave(Entity<DocumentPanel>, ConflictChoice),
    Zoom(bool),
    /// Enviar a requisição desta linha do documento.
    SendRequest(Entity<DocumentPanel>, usize),
}

/// O que pode ser iniciado na solução.
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub projects: Vec<Project>,
    /// Perfis de execução de cada projeto.
    pub profiles: HashMap<PathBuf, Vec<String>>,
}

pub struct EditorView {
    solution: Solution,
    debugger: Entity<Debugger>,
    debug_panels: Vec<(Entity<DebugPanel>, Subscription)>,
    dock: Entity<DockArea>,
    explorer: Entity<ExplorerPanel>,
    output: Entity<OutputPanel>,
    find: Entity<FindPanel>,
    problems: Entity<ProblemsPanel>,
    tests: Entity<TestsPanel>,
    git: Entity<GitPanel>,
    history: Entity<HistoryPanel>,
    diff: Option<(Entity<DiffPanel>, Subscription)>,
    test_result: Entity<TestResultPanel>,
    /// Criado na primeira requisição.
    response: Option<Entity<ResponsePanel>>,
    /// Situação do suporte a C#, para a barra de status.
    language: SharedString,
    run_options: RunOptions,
    run_choice: RunChoice,
    busy: Option<&'static str>,
    running: bool,
    /// Se o programa está em uma janela do terminal do sistema.
    running_outside: bool,
    /// Zoom do código e se há salvamento automático, para a barra de status.
    settings: Settings,
    terminals: Vec<(Entity<TerminalPanel>, Subscription)>,
    packages: Option<(Entity<PackagesPanel>, Subscription)>,
    documents: Vec<(Entity<DocumentPanel>, [Subscription; 2])>,
    active: Option<Entity<DocumentPanel>>,
    _subscriptions: [Subscription; 7],
}

impl EventEmitter<EditorEvent> for EditorView {}

impl EditorView {
    pub fn new(
        solution: Solution,
        debugger: Entity<Debugger>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let explorer = cx.new(|cx| ExplorerPanel::new(solution.clone(), cx));
        let output = cx.new(OutputPanel::new);
        let find = cx.new(|cx| FindPanel::new(solution.root.clone(), window, cx));
        let problems = cx.new(|cx| ProblemsPanel::new(solution.root.clone(), cx));
        let tests = cx.new(TestsPanel::new);
        let test_result = cx.new(|cx| TestResultPanel::new(tests.clone(), cx));
        let git = cx.new(|cx| GitPanel::new(window, cx));
        let history = cx.new(HistoryPanel::new);
        let subscriptions = [
            cx.subscribe(&git, |_, _, event: &GitEvent, cx| {
                cx.emit(EditorEvent::Git(event.clone()));
            }),
            cx.subscribe(&history, |_, _, event: &GitEvent, cx| {
                cx.emit(EditorEvent::Git(event.clone()));
            }),
            cx.subscribe(&tests, |_, _, event: &TestsEvent, cx| {
                cx.emit(EditorEvent::Tests(event.clone()));
            }),
            cx.observe(&debugger, |_, _, cx| cx.notify()),
            cx.subscribe(&problems, |_, _, OpenProblem(path, position): &OpenProblem, cx| {
                cx.emit(EditorEvent::OpenAt(path.clone(), *position));
            }),
            cx.subscribe(&explorer, |_, _, event: &ExplorerEvent, cx| {
                cx.emit(match event {
                    ExplorerEvent::LoadDir(path) => EditorEvent::LoadDir(path.clone()),
                    ExplorerEvent::OpenFile(path) => EditorEvent::OpenFile(path.clone()),
                });
            }),
            cx.subscribe(&find, |_, _, event: &FindEvent, cx| {
                cx.emit(match event {
                    FindEvent::Search(query) => EditorEvent::Search(query.clone()),
                    FindEvent::Open(path, position) => EditorEvent::OpenAt(path.clone(), *position),
                });
            }),
        ];

        let (dock, skin) = DockSkin::dock_area("editor", None, window, cx);
        skin.set_panel_style(PanelStyle::TabBar, cx);
        dock.update(cx, |dock, cx| {
            let explorer = DockLayout::tabs()
                .panel_view(panel_handle(explorer.clone()), cx)
                .panel_view(panel_handle(git.clone()), cx)
                .panel_view(panel_handle(tests.clone()), cx);
            dock.set_dock(DockPlacement::Right, explorer, window, cx);
            dock.set_dock_size(DockPlacement::Right, ui_px(320., cx), window, cx);
            let output = DockLayout::tabs()
                .panel_view(panel_handle(output.clone()), cx)
                .panel_view(panel_handle(problems.clone()), cx)
                .panel_view(panel_handle(find.clone()), cx)
                .panel_view(panel_handle(test_result.clone()), cx)
                .panel_view(panel_handle(history.clone()), cx);
            dock.set_dock(DockPlacement::Bottom, output, window, cx);
            dock.set_dock_size(DockPlacement::Bottom, ui_px(200., cx), window, cx);
        });

        Self {
            solution,
            debugger,
            debug_panels: Vec::new(),
            dock,
            explorer,
            output,
            find,
            problems,
            tests,
            git,
            history,
            diff: None,
            test_result,
            response: None,
            language: SharedString::default(),
            run_options: RunOptions::default(),
            run_choice: RunChoice::default(),
            busy: None,
            running: false,
            running_outside: false,
            settings: Settings::default(),
            terminals: Vec::new(),
            packages: None,
            documents: Vec::new(),
            active: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn solution(&self) -> &Solution {
        &self.solution
    }

    pub fn explorer(&self) -> &Entity<ExplorerPanel> {
        &self.explorer
    }

    pub fn output(&self) -> &Entity<OutputPanel> {
        &self.output
    }

    pub fn problems(&self) -> &Entity<ProblemsPanel> {
        &self.problems
    }

    pub fn debugger(&self) -> &Entity<Debugger> {
        &self.debugger
    }

    /// Acrescenta os painéis de depuração, ou os retira.
    pub fn set_debugging(&mut self, debugging: bool, window: &mut Window, cx: &mut Context<Self>) {
        for (panel, _) in std::mem::take(&mut self.debug_panels) {
            self.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
        for kind in DebugPanelKind::ALL.into_iter().filter(|_| debugging) {
            let panel = cx.new(|cx| DebugPanel::new(kind, self.debugger.clone(), window, cx));
            let subscription =
                cx.subscribe(&panel, |_, _, OpenBreakpoint(path, line): &OpenBreakpoint, cx| {
                    let line = u32::try_from(*line).unwrap_or_default();
                    cx.emit(EditorEvent::OpenAt(path.clone(), (line, 0)));
                });
            self.dock.update(cx, |dock, cx| {
                let handle = panel_handle(panel.clone());
                dock.add_panel_view(handle, DockPlacement::Bottom, None, window, cx);
            });
            self.debug_panels.push((panel, subscription));
        }
        cx.notify();
    }

    pub fn show_debug_panel(
        &mut self,
        kind: DebugPanelKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut panels = self.debug_panels.iter();
        if let Some((panel, _)) = panels.find(|(panel, _)| panel.read(cx).kind() == kind) {
            self.show_panel(&panel.clone(), DockPlacement::Bottom, window, cx);
        }
    }

    pub fn git(&self) -> &Entity<GitPanel> {
        &self.git
    }

    pub fn history(&self) -> &Entity<HistoryPanel> {
        &self.history
    }

    pub fn diff(&self) -> Option<&Entity<DiffPanel>> {
        self.diff.as_ref().map(|(diff, _)| diff)
    }

    pub fn set_git(
        &mut self,
        status: Option<Status>,
        branches: Vec<Branch>,
        commits: Vec<Commit>,
        cx: &mut Context<Self>,
    ) {
        self.git.update(cx, |git, cx| git.set(status, branches, cx));
        self.history.update(cx, |history, cx| history.set(commits, cx));
        // A branch também aparece na barra de status.
        cx.notify();
    }

    /// Mostra as diferenças na aba delas, que é sempre a mesma.
    pub fn show_diff(
        &mut self,
        source: DiffSource,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = match self.diff() {
            Some(panel) => panel.clone(),
            None => {
                let panel = cx.new(|cx| DiffPanel::new(source.clone(), cx));
                let subscription = cx.subscribe(&panel, |_, _, event: &GitEvent, cx| {
                    cx.emit(EditorEvent::Git(event.clone()));
                });
                self.diff = Some((panel.clone(), subscription));
                self.dock.update(cx, |dock, cx| {
                    let handle = panel_handle(panel.clone());
                    dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
                });
                panel
            }
        };
        panel.update(cx, |panel, cx| panel.show(source, text, cx));
        self.show_panel(&panel, DockPlacement::Center, window, cx);
    }

    /// Atualiza as diferenças, se a aba ainda mostra as mesmas.
    pub fn update_diff(&mut self, source: DiffSource, text: String, cx: &mut Context<Self>) {
        if let Some(panel) = self.diff() {
            panel.clone().update(cx, |panel, cx| {
                if *panel.source() == source {
                    panel.show(source, text, cx);
                }
            });
        }
    }

    pub fn close_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((panel, _)) = self.diff.take() {
            self.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
    }

    pub fn show_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.git.clone(), DockPlacement::Right, window, cx);
    }

    pub fn show_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.history.clone(), DockPlacement::Bottom, window, cx);
    }

    pub fn tests(&self) -> &Entity<TestsPanel> {
        &self.tests
    }

    pub fn response(&self) -> Option<&Entity<ResponsePanel>> {
        self.response.as_ref()
    }

    pub fn show_response(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ResponsePanel> {
        let panel = match &self.response {
            Some(panel) => panel.clone(),
            None => {
                let panel = cx.new(|cx| ResponsePanel::new(window, cx));
                self.dock.update(cx, |dock, cx| {
                    let handle = panel_handle(panel.clone());
                    dock.add_panel_view(handle, DockPlacement::Bottom, None, window, cx);
                });
                self.response = Some(panel.clone());
                panel
            }
        };
        self.show_panel(&panel, DockPlacement::Bottom, window, cx);
        panel
    }

    pub fn show_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.tests.clone(), DockPlacement::Right, window, cx);
    }

    pub fn show_test_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.test_result.clone(), DockPlacement::Bottom, window, cx);
    }

    pub fn run_choice(&self) -> &RunChoice {
        &self.run_choice
    }

    /// Recebe as opções e aproveita a escolha da sessão anterior no que ela ainda valer.
    pub fn set_run_options(
        &mut self,
        options: RunOptions,
        choice: RunChoice,
        cx: &mut Context<Self>,
    ) {
        self.run_options = options;
        self.run_choice = choice;
        self.fix_run_choice();
        cx.notify();
    }

    fn fix_run_choice(&mut self) {
        let projects = &self.run_options.projects;
        let is_valid = |file: &PathBuf| projects.iter().any(|project| project.file == *file);
        if !self.run_choice.project.as_ref().is_some_and(is_valid) {
            self.run_choice.project = projects.first().map(|project| project.file.clone());
        }
        let profiles = self.profiles();
        if !self.run_choice.profile.as_ref().is_some_and(|profile| profiles.contains(profile)) {
            self.run_choice.profile = profiles.first().cloned();
        }
    }

    fn profiles(&self) -> Vec<String> {
        let project = self.run_choice.project.as_ref();
        project.and_then(|file| self.run_options.profiles.get(file)).cloned().unwrap_or_default()
    }

    fn change_run(&mut self, change: impl FnOnce(&mut RunChoice), cx: &mut Context<Self>) {
        change(&mut self.run_choice);
        self.fix_run_choice();
        cx.notify();
    }

    /// Texto da barra de status durante um trabalho demorado.
    pub fn set_busy(&mut self, busy: Option<&'static str>, cx: &mut Context<Self>) {
        self.busy = busy;
        cx.notify();
    }

    pub fn set_settings(&mut self, settings: Settings, cx: &mut Context<Self>) {
        self.settings = settings;
        cx.notify();
    }

    pub fn set_outside(&mut self, outside: bool, cx: &mut Context<Self>) {
        self.run_choice.outside = outside;
        cx.notify();
    }

    pub fn set_running(&mut self, running: bool, outside: bool, cx: &mut Context<Self>) {
        self.running = running;
        self.running_outside = outside;
        cx.notify();
    }

    pub fn terminals(&self) -> impl Iterator<Item = &Entity<TerminalPanel>> {
        self.terminals.iter().map(|(panel, _)| panel)
    }

    pub fn add_terminal(
        &mut self,
        command: TerminalCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TerminalPanel> {
        let panel = cx.new(|cx| TerminalPanel::new(command, cx));
        let subscription = cx.subscribe(&panel, |_, panel, event: &TerminalEvent, cx| {
            cx.emit(EditorEvent::Terminal(panel, event.clone()));
        });
        self.terminals.push((panel.clone(), subscription));
        self.dock.update(cx, |dock, cx| {
            let handle = panel_handle(panel.clone());
            dock.add_panel_view(handle, DockPlacement::Bottom, None, window, cx);
        });
        self.show_panel(&panel, DockPlacement::Bottom, window, cx);
        let focus = panel.focus_handle(cx);
        focus.focus(window, cx);
        panel
    }

    pub fn remove_terminal(
        &mut self,
        panel: &Entity<TerminalPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.terminals.retain(|(terminal, _)| terminal != panel);
        self.dock.update(cx, |dock, cx| dock.remove_panel(panel.clone(), window, cx));
        cx.notify();
    }

    pub fn show_packages(&mut self, dotnet: Dotnet, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((panel, _)) = &self.packages {
            return self.show_panel(&panel.clone(), DockPlacement::Center, window, cx);
        }
        let projects = self.solution.projects().into_iter().filter(|project| project.exists);
        let projects = projects.cloned().collect();
        let panel = cx.new(|cx| PackagesPanel::new(dotnet, projects, window, cx));
        let subscription =
            cx.subscribe_in(&panel, window, |this, panel, event, window, cx| match event {
                PackagesEvent::Log(line) => cx.emit(EditorEvent::Log(line.clone())),
                PackagesEvent::CloseRequested => {
                    this.packages = None;
                    this.dock.update(cx, |dock, cx| dock.remove_panel(panel.clone(), window, cx));
                }
            });
        self.packages = Some((panel.clone(), subscription));
        self.dock.update(cx, |dock, cx| {
            let handle = panel_handle(panel.clone());
            dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
        });
        self.show_panel(&panel, DockPlacement::Center, window, cx);
    }

    /// Só arquivos C# têm pontos de interrupção.
    pub fn toggle_breakpoint(&mut self, path: &Path, line: usize, cx: &mut Context<Self>) {
        if path.extension().is_some_and(|extension| extension == "cs") {
            self.debugger.update(cx, |debugger, cx| debugger.toggle_breakpoint(path, line, cx));
        }
    }

    pub fn show_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.output.clone(), DockPlacement::Bottom, window, cx);
    }

    pub fn show_problems(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.problems.clone(), DockPlacement::Bottom, window, cx);
    }

    pub fn set_language_status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.language = text.into();
        cx.notify();
    }

    /// Mostra o painel de busca com uma lista pronta, como a de referências.
    pub fn show_locations(
        &mut self,
        title: &str,
        results: SearchResults,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_panel(&self.find.clone(), DockPlacement::Bottom, window, cx);
        self.find.update(cx, |find, cx| find.show_locations(title, results, cx));
    }

    /// Texto em edição dos arquivos com alterações não salvas.
    pub fn unsaved_texts(&self, cx: &App) -> HashMap<PathBuf, String> {
        let text = |panel: Entity<DocumentPanel>| {
            let panel = panel.read(cx);
            (panel.document().path().to_path_buf(), panel.text(cx).into())
        };
        self.dirty(cx).into_iter().map(text).collect()
    }

    pub fn find_panel(&self) -> &Entity<FindPanel> {
        &self.find
    }

    /// Mostra o painel de busca com o texto selecionado no editor, se houver.
    pub fn show_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected =
            self.active.as_ref().map(|active| active.read(cx).editor().read(cx).selected_value());
        self.show_panel(&self.find.clone(), DockPlacement::Bottom, window, cx);
        self.find.update(cx, |find, cx| find.start(selected.unwrap_or_default(), window, cx));
    }

    fn show_panel<P: Render>(
        &mut self,
        panel: &Entity<P>,
        placement: DockPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        self.dock.update(cx, |dock, cx| {
            if placement != DockPlacement::Center && !dock.is_dock_open(placement) {
                dock.toggle_dock(placement, window, cx);
            }
            dock.select_panel(id, window, cx);
        });
    }

    pub fn active(&self) -> Option<&Entity<DocumentPanel>> {
        self.active.as_ref()
    }

    pub fn documents(&self) -> impl Iterator<Item = &Entity<DocumentPanel>> {
        self.documents.iter().map(|(document, _)| document)
    }

    /// Abas com alterações não salvas.
    pub fn dirty(&self, cx: &App) -> Vec<Entity<DocumentPanel>> {
        self.documents().filter(|document| document.read(cx).is_dirty()).cloned().collect()
    }

    pub fn find(&self, path: &Path, cx: &App) -> Option<Entity<DocumentPanel>> {
        self.documents().find(|panel| panel.read(cx).document().path() == path).cloned()
    }

    pub fn set_dir(
        &mut self,
        path: PathBuf,
        entries: Result<Vec<DirEntry>, SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.explorer.update(cx, |explorer, cx| explorer.set_dir(path, entries, cx));
    }

    /// Mostra o documento em uma aba nova e passa o foco para ela.
    pub fn add_document(
        &mut self,
        document: Document,
        text: String,
        style: EditorStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DocumentPanel> {
        let panel = cx.new(|cx| DocumentPanel::new(document, text, style, window, cx));
        let subscriptions = [
            cx.subscribe(&panel, |this, panel, event: &DocumentEvent, cx| match event {
                DocumentEvent::Activated => this.set_active(panel, cx),
                DocumentEvent::CloseRequested => cx.emit(EditorEvent::CloseRequested(panel)),
                DocumentEvent::Open(path, position) => {
                    cx.emit(EditorEvent::OpenAt(path.clone(), *position));
                }
                DocumentEvent::ApplyEdits(edits, before) => {
                    cx.emit(EditorEvent::ApplyEdits(edits.clone(), before.clone()));
                }
                DocumentEvent::GutterClicked(line) if panel.read(cx).is_http() => {
                    cx.emit(EditorEvent::SendRequest(panel, *line));
                }
                DocumentEvent::GutterClicked(line) => {
                    let path = panel.read(cx).document().path().to_path_buf();
                    this.toggle_breakpoint(&path, *line, cx);
                }
                DocumentEvent::Edited => cx.emit(EditorEvent::Edited(panel)),
                DocumentEvent::Resolve(choice) => {
                    cx.emit(EditorEvent::ResolveSave(panel, *choice));
                }
                DocumentEvent::Zoom(larger) => cx.emit(EditorEvent::Zoom(*larger)),
            }),
            cx.observe(&panel, |_, _, cx| cx.notify()),
        ];
        self.documents.push((panel.clone(), subscriptions));
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(panel.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
        });
        self.activate(&panel, window, cx);
        panel
    }

    pub fn activate(
        &mut self,
        panel: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        self.dock.update(cx, |dock, cx| dock.select_panel(id, window, cx));
        panel.update(cx, |panel, cx| panel.focus(window, cx));
        self.set_active(panel.clone(), cx);
    }

    fn set_active(&mut self, panel: Entity<DocumentPanel>, cx: &mut Context<Self>) {
        let previous = self.active.replace(panel.clone());
        if let Some(previous) = previous.filter(|previous| *previous != panel) {
            cx.emit(EditorEvent::Left(previous));
        }
        cx.notify();
    }

    /// Fecha a aba sem perguntar. Alterações não salvas são perdidas.
    pub fn remove_document(
        &mut self,
        panel: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.documents.retain(|(document, _)| document != panel);
        if self.active.as_ref() == Some(panel) {
            // Se sobrar aba, o dock ativa outra e ela avisa.
            self.active = None;
        }
        self.dock.update(cx, |dock, cx| dock.remove_panel(panel.clone(), window, cx));
        cx.notify();
    }

    pub fn toggle_dock(
        &mut self,
        placement: DockPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dock.update(cx, |dock, cx| dock.toggle_dock(placement, window, cx));
    }

    /// Mantém a proporção dos painéis laterais quando a escala muda.
    pub fn scale_docks(&mut self, ratio: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.dock.update(cx, |dock, cx| {
            for placement in [DockPlacement::Right, DockPlacement::Bottom] {
                if let Some(size) = dock.dock_size(placement) {
                    dock.set_dock_size(placement, size * ratio, window, cx);
                }
            }
        });
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let run = self.render_run_controls(cx);
        let colors = accents(cx);
        let has_document = self.active.is_some();
        let is_dirty = self.active.as_ref().is_some_and(|active| active.read(cx).is_dirty());
        let any_dirty = !self.dirty(cx).is_empty();
        let button = |id: &'static str, icon: Icon, label: &'static str, action: &dyn Action| {
            let action = action.boxed_clone();
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(label)
                .accessibility_label(label)
                .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
        };
        // Desfazer e refazer agem no que tem foco, que o clique no botão teria levado embora.
        let edit = |id: &'static str, icon: AppIcon, label: &'static str, action: &dyn Action| {
            let (action, active) = (action.boxed_clone(), self.active.clone());
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::new(icon))
                .tooltip(label)
                .accessibility_label(label)
                .disabled(!has_document)
                .on_click(move |_, window, cx| {
                    if let Some(active) = &active {
                        active.update(cx, |active, cx| active.focus(window, cx));
                        window.dispatch_action(action.boxed_clone(), cx);
                    }
                })
        };
        let separator = || div().w(px(1.)).h(ui(18.)).mx_1().bg(cx.theme().border);
        h_flex()
            .px_2()
            .pb_1()
            .gap_0p5()
            .child(
                button(
                    "tool-save",
                    Icon::new(AppIcon::Save).when(is_dirty, |icon| icon.text_color(colors.blue)),
                    "Salvar (Ctrl+S)",
                    &Save,
                )
                .disabled(!is_dirty),
            )
            .child(
                button(
                    "tool-save-all",
                    Icon::new(AppIcon::SaveAll)
                        .when(any_dirty, |icon| icon.text_color(colors.blue)),
                    "Salvar tudo (Ctrl+Shift+S)",
                    &SaveAll,
                )
                .disabled(!any_dirty),
            )
            .child(separator())
            .child(edit("tool-undo", AppIcon::Undo, "Desfazer (Ctrl+Z)", &Undo))
            .child(edit("tool-redo", AppIcon::Redo, "Refazer (Ctrl+Y)", &Redo))
            .child(separator())
            .child(run)
    }

    /// Configuração, projeto, perfil e os botões Iniciar e Parar.
    fn render_run_controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let menu =
            |id: &'static str, label: SharedString, hint: &'static str, items: Vec<RunItem>| {
                let this = this.clone();
                Button::new(id)
                    .small()
                    .outline()
                    .label(label)
                    .accessibility_label(hint)
                    .tooltip(hint)
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu, _, _| {
                        for RunItem { label, checked, change } in items.clone() {
                            let this = this.clone();
                            let item = PopupMenuItem::new(label).checked(checked).on_click(
                                move |_, _, cx| {
                                    let change = change.clone();
                                    this.update(cx, |this, cx| {
                                        this.change_run(|choice| *choice = change, cx);
                                    });
                                },
                            );
                            menu = menu.item(item);
                        }
                        menu
                    })
            };
        let choice = &self.run_choice;
        let item = |label: String, checked: bool, change: RunChoice| RunItem {
            label: label.into(),
            checked,
            change,
        };
        let configurations = [("Debug", false), ("Release", true)].map(|(name, release)| {
            item(name.into(), choice.release == release, RunChoice { release, ..choice.clone() })
        });
        let projects = self.run_options.projects.iter().map(|project| {
            let change =
                RunChoice { project: Some(project.file.clone()), profile: None, ..choice.clone() };
            item(project.name.clone(), choice.project.as_ref() == Some(&project.file), change)
        });
        let projects: Vec<_> = projects.collect();
        let profiles = self.profiles().into_iter().map(|profile| {
            let checked = choice.profile.as_ref() == Some(&profile);
            item(profile.clone(), checked, RunChoice { profile: Some(profile), ..choice.clone() })
        });
        let profiles: Vec<_> = profiles.collect();

        let project = projects.iter().find(|project| project.checked);
        let project = project.map(|project| project.label.clone());
        let is_active = self.running || self.busy.is_some();
        let debugger = self.debugger.read(cx);
        let (is_debugging, is_stopped) = (debugger.is_active(), debugger.stopped().is_some());
        let command =
            |id: &'static str, icon: AppIcon, label: &'static str, action: Box<dyn Action>| {
                Button::new(id)
                    .small()
                    .ghost()
                    .icon(Icon::new(icon).text_color(cx.theme().info))
                    .tooltip(label)
                    .accessibility_label(label)
                    .disabled(!is_stopped)
                    .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
            };
        let configuration = if choice.release { "Release" } else { "Debug" };
        h_flex()
            .gap_1p5()
            .child(menu(
                "run-configuration",
                configuration.into(),
                "Configuração",
                configurations.to_vec(),
            ))
            .when(projects.len() > 1, |bar| {
                let label = project.clone().unwrap_or_default();
                bar.child(menu("run-project", label, "Projeto de inicialização", projects))
            })
            .when(profiles.len() > 1, |bar| {
                let label = choice.profile.clone().unwrap_or_default().into();
                bar.child(menu("run-profile", label, "Perfil de execução", profiles))
            })
            .child(
                Button::new("run")
                    .small()
                    .outline()
                    .icon(Icon::new(AppIcon::Play).text_color(cx.theme().success))
                    .label(match is_debugging {
                        true => "Continuar".into(),
                        false => project.clone().unwrap_or_else(|| "Iniciar".into()),
                    })
                    .tooltip(if is_debugging { "Continuar (F5)" } else { "Iniciar e depurar (F5)" })
                    .accessibility_label(if is_debugging { "Continuar" } else { "Iniciar" })
                    .disabled(match is_debugging {
                        true => !is_stopped,
                        false => project.is_none() || self.busy.is_some(),
                    })
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Debug), cx)),
            )
            .when(!is_debugging, |bar| bar.child(self.render_where_to_run()))
            .when(!is_active, |bar| {
                bar.child(
                    Button::new("watch")
                        .small()
                        .ghost()
                        .icon(Icon::new(AppIcon::Fire).text_color(cx.theme().primary))
                        .tooltip("Iniciar com Hot Reload (Alt+F10)")
                        .accessibility_label("Iniciar com Hot Reload")
                        .disabled(project.is_none())
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(Watch), cx)),
                )
            })
            .when(is_debugging, |bar| {
                bar.child(
                    command("pause", AppIcon::Pause, "Pausar", Box::new(Pause))
                        .disabled(is_stopped),
                )
            })
            .when(is_active, |bar| {
                bar.child(
                    Button::new("stop")
                        .small()
                        .ghost()
                        .icon(Icon::new(AppIcon::Stop).text_color(cx.theme().danger))
                        .tooltip("Parar (Shift+F5)")
                        .accessibility_label("Parar")
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(Stop), cx)),
                )
            })
            .when(is_debugging, |bar| {
                let (over, into) = ("Contornar (F10)", "Intervir (F11)");
                bar.child(command("step-over", AppIcon::StepOver, over, Box::new(StepOver)))
                    .child(command("step-into", AppIcon::StepInto, into, Box::new(StepInto)))
                    .child(command(
                        "step-out",
                        AppIcon::StepOut,
                        "Sair do método (Shift+F11)",
                        Box::new(StepOut),
                    ))
            })
    }

    /// Seta ao lado de Iniciar, com o terminal que vai receber o programa.
    fn render_where_to_run(&self) -> impl IntoElement + use<> {
        let outside = self.run_choice.outside;
        let icon = if outside { AppIcon::Console } else { AppIcon::PanelBottom };
        Button::new("run-where")
            .small()
            .ghost()
            .tooltip("Onde executar")
            .accessibility_label("Onde executar")
            // Como conteúdo, e não como ícone: só com ícone o botão é quadrado e corta a seta.
            .child(Icon::new(icon).small())
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let option = |icon: AppIcon, label: &'static str, hint: &'static str, value| {
                    PopupMenuItem::element(move |_, cx| {
                        v_flex().py_1().child(label).child(
                            div().text_xs().text_color(cx.theme().muted_foreground).child(hint),
                        )
                    })
                    .accessibility_label(label)
                    .icon(icon)
                    .checked(outside == value)
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(Box::new(RunOutside(value)), cx);
                    })
                };
                menu.check_side(Side::Right)
                    .item(option(
                        AppIcon::PanelBottom,
                        "Terminal da Olaria",
                        "Em uma aba do painel de baixo",
                        false,
                    ))
                    .item(option(
                        AppIcon::Console,
                        "Terminal do Linux",
                        "Em uma janela do terminal do sistema",
                        true,
                    ))
            })
    }

    fn render_zoom(&self) -> impl IntoElement + use<> {
        let current = self.settings.editor_zoom;
        Button::new("editor-zoom")
            .xsmall()
            .ghost()
            .label(format!("{current}%"))
            .tooltip("Zoom do editor (Ctrl+roda do mouse)")
            .accessibility_label(format!("Mudar o zoom do editor, em {current}%"))
            .dropdown_menu(move |mut menu, _, _| {
                for value in EDITOR_ZOOMS {
                    let item = PopupMenuItem::new(format!("{value}%"))
                        .checked(value == current)
                        .action(Box::new(SetEditorZoom(value)));
                    menu = menu.item(item);
                }
                menu
            })
    }

    fn render_status(&self, cx: &App) -> impl IntoElement + use<> {
        let bar =
            h_flex().h(ui(26.)).px_3().gap_4().text_xs().text_color(cx.theme().muted_foreground);
        let language = self.language.clone();
        let branch = self.git.read(cx).status().map(|status| {
            let name = status.branch.clone().unwrap_or_else(|| "sem branch".into());
            h_flex()
                .gap_1()
                .child(Icon::new(AppIcon::Branch).xsmall())
                .child(name)
                .when(status.ahead > 0, |label| label.child(format!("↑{}", status.ahead)))
                .when(status.behind > 0, |label| label.child(format!("↓{}", status.behind)))
        });
        let Some(active) = self.active.as_ref().map(|active| active.read(cx)) else {
            return bar
                .child(self.busy.unwrap_or("Pronto"))
                .child(div().flex_1())
                .children(branch)
                .child(language);
        };
        let (line, column) = active.cursor(cx);
        let document = active.document();
        // Enquanto a gravação automática não chega, "não salvas" só assustaria.
        let is_safe = !active.is_dirty() || self.settings.auto_save == AutoSave::AfterDelay;
        let idle: SharedString = if active.problem().is_some() {
            "Salvamento automático em pausa".into()
        } else if self.running && self.debugger.read(cx).stopped().is_some() {
            "Parado".into()
        } else if self.running_outside {
            "Em execução no terminal do Linux".into()
        } else if self.running {
            "Em execução".into()
        } else if !is_safe {
            "Alterações não salvas".into()
        } else {
            match active.saved_at() {
                Some(time) => format!("Salvo às {}", time.strftime("%H:%M")).into(),
                None => "Pronto".into(),
            }
        };
        let idle = self.busy.map_or(idle, SharedString::from);
        bar.child(idle)
            .child(div().flex_1())
            .children(branch)
            .child(language)
            .child(format!("Ln {line}, Col {column}"))
            .child(self.render_zoom())
            .child(document.line_ending().label())
            .child(document.encoding().label())
    }
}

#[derive(Clone)]
struct RunItem {
    label: SharedString,
    checked: bool,
    change: RunChoice,
}

impl Render for EditorView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(self.render_toolbar(cx))
            .child(div().flex_1().min_h_0().px_2().child(self.dock.clone()))
            .child(self.render_status(cx))
    }
}
