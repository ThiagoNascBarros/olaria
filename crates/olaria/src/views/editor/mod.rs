//! Editor screen: solutions, tabbed documents, output and status bar.

mod configs;
pub mod context_menu;
mod debug;
mod document;
mod explorer;
mod find;
mod git;
pub mod guides;
mod layout;
mod multi_edit;
mod output;
mod packages;
mod panels;
mod problems;
mod quick_find;
mod replace_preview;
mod response;
mod run_options;
mod sdk_picker;
pub mod solution_packages;
mod startup;
mod tabs;
mod terminal;
mod tests;
pub mod visuals;

use std::{collections::HashMap, path::PathBuf};

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, SharedString, Subscription, Window,
    component::dock::{DockArea, DockLayout, DockPlacement, DockSkin, PanelStyle, panel_handle},
};
use olaria_core::{
    config::{session::RunChoice, settings::Settings},
    dotnet::solution::{DirEntry, Project, Solution},
    editing::{replace::ReplacePlan, search::SearchQuery},
};

pub use crate::views::project_properties::{ProjectPropertiesPanel, PropertiesEvent};
pub use context_menu::{ExplorerCommand, Ready, Target, TargetKind};
pub use debug::{DebugPanel, DebugPanelKind, OpenBreakpoint};
pub use document::{ConflictChoice, DocumentEvent, DocumentPanel, FindElsewhere, SaveProblem};
pub use explorer::{
    Clip, ExplorerEvent, ExplorerPanel, FilterRequest, NamePlace, NameRequest, OnName, Only,
};
pub use find::{FindEvent, FindPanel};
pub use git::{DiffPanel, DiffSource, GitEvent, GitPanel, HistoryPanel};
pub use output::OutputPanel;
pub use packages::{PackagesEvent, PackagesPanel};
pub use problems::{OpenProblem, ProblemsPanel};
pub use quick_find::{QuickFind, QuickFindEvent, QuickScope, QuickStatus};
pub use response::ResponsePanel;
pub use solution_packages::{SolutionPackagesEvent, SolutionPackagesPanel, SolutionTab};
pub use terminal::{TerminalCommand, TerminalEvent, TerminalPanel};
pub use tests::{TestResultPanel, TestsEvent, TestsPanel};

use crate::{
    integrations::debugger::Debugger,
    integrations::language::{FileEdits, OpenTexts},
    theme::ui_px,
};

#[derive(Debug, Clone)]
pub enum EditorEvent {
    LoadDir(PathBuf),
    /// "Desfazer" after removing a dependency.
    UndoReference,
    /// The configuration or platform lists changed the active one.
    ConfigChosen,
    /// "Gerenciador de Configurações..." in a list.
    ConfigManager,
    /// Something to do on the "NuGet - Solução" tab.
    SolutionPackages(SolutionPackagesEvent),
    /// An SDK from the status bar; `None`: "Usar o mais novo instalado".
    SdkChosen(Option<String>),
    OpenFile(PathBuf),
    OpenAt(PathBuf, (u32, u32)),
    Search(SearchQuery, QuickScope),
    /// Plan a replacement in files, for the preview.
    PreviewReplace {
        query: SearchQuery,
        replacement: String,
        scope: QuickScope,
    },
    ApplyReplace(ReplacePlan),
    UndoReplace,
    /// The quick bar of this tab moves on to another file.
    FindElsewhere(Entity<DocumentPanel>, FindElsewhere),
    /// "Replace all" of the quick bar in many files: shows the preview in the panel.
    ReplaceInFiles {
        query: SearchQuery,
        replacement: String,
        scope: QuickScope,
    },
    CloseRequested(Entity<DocumentPanel>),
    ApplyEdits(FileEdits, OpenTexts),
    Terminal(Entity<TerminalPanel>, TerminalEvent),
    Log(String),
    Tests(TestsEvent),
    Git(GitEvent),
    Edited(Entity<DocumentPanel>),
    /// The user switched to another tab.
    Left(Entity<DocumentPanel>),
    ResolveSave(Entity<DocumentPanel>, ConflictChoice),
    Zoom(bool),
    /// A command of the "Soluções" tree, from its menu or its shortcut.
    ExplorerCommand(ExplorerCommand, Target),
    /// Send the request on this line of the document.
    SendRequest(Entity<DocumentPanel>, usize),
    /// Something changed on the properties tab of a project.
    ProjectProperties(Entity<ProjectPropertiesPanel>, PropertiesEvent),
    /// The tree's search or filter: compute it in the background. `None`: nothing to compute.
    ExplorerFilter(Option<FilterRequest>),
    /// "Mostrar todos os arquivos" changed: it is kept in the session.
    ExplorerShowAll,
}

/// What can be started in the solution.
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub projects: Vec<Project>,
    /// Launch profiles of each project.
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
    /// Created on the first request.
    response: Option<Entity<ResponsePanel>>,
    /// State of C# support, for the status bar.
    language: SharedString,
    run_options: RunOptions,
    run_choice: RunChoice,
    /// The solution's configurations and platforms; `None` for a folder.
    configurations: Option<(Vec<String>, Vec<String>)>,
    /// The SDKs of the status bar; `None` until read.
    sdk: Option<olaria_core::dotnet::global_json::SdkChoice>,
    busy: Option<&'static str>,
    /// How the last job ended, shown when nothing else is going on.
    note: Option<SharedString>,
    /// What "Desfazer" in the status bar takes back, for a few seconds.
    undo: Option<SharedString>,
    running: bool,
    /// Whether the program runs in a system terminal window.
    running_outside: bool,
    /// Code zoom and whether autosave is on, for the status bar.
    settings: Settings,
    terminals: Vec<(Entity<TerminalPanel>, Subscription)>,
    packages: Option<(Entity<PackagesPanel>, Subscription)>,
    solution_packages: Option<(Entity<SolutionPackagesPanel>, Subscription)>,
    /// One "Propriedades" tab per project.
    properties: Vec<(Entity<ProjectPropertiesPanel>, Subscription)>,
    documents: Vec<(Entity<DocumentPanel>, [Subscription; 2])>,
    active: Option<Entity<DocumentPanel>>,
    /// The last replacement in files, while "Desfazer" can bring it back.
    replace_undo: Option<SharedString>,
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
        let explorer = cx.new(|cx| ExplorerPanel::new(solution.clone(), window, cx));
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
            cx.subscribe_in(&explorer, window, |this, _, event: &ExplorerEvent, window, cx| {
                cx.emit(match event {
                    ExplorerEvent::LoadDir(path) => EditorEvent::LoadDir(path.clone()),
                    ExplorerEvent::OpenFile(path) => EditorEvent::OpenFile(path.clone()),
                    ExplorerEvent::Command(command, target) => {
                        EditorEvent::ExplorerCommand(*command, target.clone())
                    }
                    ExplorerEvent::Filter(request) => EditorEvent::ExplorerFilter(request.clone()),
                    ExplorerEvent::ShowAll(_) => EditorEvent::ExplorerShowAll,
                    ExplorerEvent::SyncActive => return this.sync_explorer(cx),
                    ExplorerEvent::ReturnFocus => {
                        if let Some(active) = this.active.clone() {
                            active.update(cx, |active, cx| active.focus(window, cx));
                        }
                        return;
                    }
                });
            }),
            cx.subscribe(&find, |_, _, event: &FindEvent, cx| {
                cx.emit(match event {
                    FindEvent::Search(query, scope) => EditorEvent::Search(query.clone(), *scope),
                    FindEvent::Open(path, position) => EditorEvent::OpenAt(path.clone(), *position),
                    FindEvent::Preview { query, replacement, scope } => {
                        EditorEvent::PreviewReplace {
                            query: query.clone(),
                            replacement: replacement.clone(),
                            scope: *scope,
                        }
                    }
                    FindEvent::Apply(plan) => EditorEvent::ApplyReplace(plan.clone()),
                    FindEvent::Undo => EditorEvent::UndoReplace,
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
            configurations: None,
            sdk: None,
            busy: None,
            note: None,
            undo: None,
            running: false,
            running_outside: false,
            settings: Settings::default(),
            terminals: Vec::new(),
            packages: None,
            solution_packages: None,
            properties: Vec::new(),
            documents: Vec::new(),
            active: None,
            replace_undo: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn solution(&self) -> &Solution {
        &self.solution
    }

    /// Takes the solution read again after a change to its file, such as a new solution folder.
    pub fn set_solution(&mut self, solution: Solution, cx: &mut Context<Self>) {
        self.solution = solution.clone();
        self.explorer.update(cx, |explorer, cx| explorer.set_solution(solution, cx));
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

    pub fn git(&self) -> &Entity<GitPanel> {
        &self.git
    }

    pub fn history(&self) -> &Entity<HistoryPanel> {
        &self.history
    }

    pub fn diff(&self) -> Option<&Entity<DiffPanel>> {
        self.diff.as_ref().map(|(diff, _)| diff)
    }

    pub fn tests(&self) -> &Entity<TestsPanel> {
        &self.tests
    }

    pub fn response(&self) -> Option<&Entity<ResponsePanel>> {
        self.response.as_ref()
    }

    /// New preferences; the open tabs show the editor options at once.
    pub fn set_settings(
        &mut self,
        settings: Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed_editor = settings.editor != self.settings.editor;
        self.settings = settings;
        if changed_editor {
            let options = self.settings.editor.clone();
            for panel in self.documents().cloned().collect::<Vec<_>>() {
                panel.update(cx, |panel, cx| panel.set_visual_options(&options, window, cx));
            }
        }
        cx.notify();
    }

    pub fn terminals(&self) -> impl Iterator<Item = &Entity<TerminalPanel>> {
        self.terminals.iter().map(|(panel, _)| panel)
    }

    pub fn set_language_status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.language = text.into();
        cx.notify();
    }

    pub fn find_panel(&self) -> &Entity<FindPanel> {
        &self.find
    }

    /// Shows "Desfazer substituição" in the status bar and the panel, or hides it.
    pub fn set_replace_undo(&mut self, undo: Option<SharedString>, cx: &mut Context<Self>) {
        self.replace_undo = undo.clone();
        self.find.update(cx, |find, cx| find.set_undo(undo, cx));
        cx.notify();
    }

    pub fn set_dir(
        &mut self,
        path: PathBuf,
        entries: Result<Vec<DirEntry>, SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.explorer.update(cx, |explorer, cx| explorer.set_dir(path, entries, cx));
    }
}
