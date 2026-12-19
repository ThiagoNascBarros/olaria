//! Editor screen: solutions, tabbed documents, output and status bar.

pub mod context_menu;
mod debug;
mod document;
mod explorer;
mod find;
mod git;
mod layout;
mod output;
mod packages;
mod panels;
mod problems;
mod quick_find;
mod replace_preview;
mod response;
mod run_options;
mod startup;
mod tabs;
mod terminal;
mod tests;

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

pub use context_menu::{ExplorerCommand, Ready, Target, TargetKind};
pub use debug::{DebugPanel, DebugPanelKind, OpenBreakpoint};
pub use document::{ConflictChoice, DocumentEvent, DocumentPanel, FindElsewhere, SaveProblem};
pub use explorer::{Clip, ExplorerEvent, ExplorerPanel, NamePlace, NameRequest, OnName};
pub use find::{FindEvent, FindPanel};
pub use git::{DiffPanel, DiffSource, GitEvent, GitPanel, HistoryPanel};
pub use output::OutputPanel;
pub use packages::{PackagesEvent, PackagesPanel};
pub use problems::{OpenProblem, ProblemsPanel};
pub use quick_find::{QuickFind, QuickFindEvent, QuickScope, QuickStatus};
pub use response::ResponsePanel;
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
    busy: Option<&'static str>,
    /// How the last job ended, shown when nothing else is going on.
    note: Option<SharedString>,
    running: bool,
    /// Whether the program runs in a system terminal window.
    running_outside: bool,
    /// Code zoom and whether autosave is on, for the status bar.
    settings: Settings,
    terminals: Vec<(Entity<TerminalPanel>, Subscription)>,
    packages: Option<(Entity<PackagesPanel>, Subscription)>,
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
                    ExplorerEvent::Command(command, target) => {
                        EditorEvent::ExplorerCommand(*command, target.clone())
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
            busy: None,
            note: None,
            running: false,
            running_outside: false,
            settings: Settings::default(),
            terminals: Vec::new(),
            packages: None,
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

    pub fn set_settings(&mut self, settings: Settings, cx: &mut Context<Self>) {
        self.settings = settings;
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
