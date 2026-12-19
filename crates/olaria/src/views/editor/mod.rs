//! Editor screen: solutions, tabbed documents, output and status bar.

pub mod context_menu;
mod debug;
mod document;
mod explorer;
mod find;
mod git;
mod groups;
mod layout;
mod layout_state;
mod mirror;
mod output;
mod packages;
mod panels;
mod problems;
mod response;
mod run_options;
mod split;
mod startup;
mod tab_bar;
mod tab_menu;
mod tabs;
mod terminal;
mod tests;
mod view_panel;

use std::{cell::Cell, collections::HashMap, path::PathBuf, rc::Rc};

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, SharedString, Subscription, Window,
    component::dock::{
        DockArea, DockEvent, DockLayout, DockPlacement, DockSkin, PanelId, PanelStyle, panel_handle,
    },
};
use olaria_core::{
    config::{
        session::RunChoice,
        settings::{OpenSource, Settings, TabSettings},
    },
    dotnet::solution::{DirEntry, Project, Solution},
    editing::search::SearchQuery,
};

pub use context_menu::{ExplorerCommand, Ready, Target, TargetKind};
pub use debug::{DebugPanel, DebugPanelKind, OpenBreakpoint};
pub use document::{ConflictChoice, DocumentEvent, DocumentPanel, SaveProblem};
pub use explorer::{Clip, ExplorerEvent, ExplorerPanel, NamePlace, NameRequest, OnName};
pub use find::{FindEvent, FindPanel};
pub use git::{DiffPanel, DiffSource, GitEvent, GitPanel, HistoryPanel};
pub use groups::DocumentTab;
pub use output::OutputPanel;
pub use packages::{PackagesEvent, PackagesPanel};
pub use problems::{OpenProblem, ProblemsPanel};
pub use response::ResponsePanel;
pub use tab_menu::TabCommand;
pub use terminal::{TerminalCommand, TerminalEvent, TerminalPanel};
pub use tests::{TestResultPanel, TestsEvent, TestsPanel};
pub use view_panel::DocumentViewPanel;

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
    /// Open with a single click or from a search, which may use the preview tab.
    Preview(PathBuf, Option<(u32, u32)>, OpenSource),
    Search(SearchQuery),
    CloseRequested(Entity<DocumentPanel>),
    /// "Fechar todos…": asks once about the unsaved ones.
    CloseMany(Vec<Entity<DocumentPanel>>),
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
    /// "Nova Janela" tabs.
    views: Vec<(Entity<DocumentViewPanel>, Subscription)>,
    active: Option<Entity<DocumentPanel>>,
    /// Document tabs, most recently used first.
    recent: Vec<PanelId>,
    /// Read by the tab bar as it draws.
    tab_settings: Rc<Cell<TabSettings>>,
    _subscriptions: [Subscription; 8],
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
                    ExplorerEvent::Preview(path) => {
                        EditorEvent::Preview(path.clone(), None, OpenSource::Explorer)
                    }
                    ExplorerEvent::Command(command, target) => {
                        EditorEvent::ExplorerCommand(*command, target.clone())
                    }
                });
            }),
            cx.subscribe(&find, |_, _, event: &FindEvent, cx| {
                cx.emit(match event {
                    FindEvent::Search(query) => EditorEvent::Search(query.clone()),
                    FindEvent::Open(path, position) => {
                        EditorEvent::Preview(path.clone(), Some(*position), OpenSource::Find)
                    }
                });
            }),
        ];

        let tab_settings = Rc::new(Cell::new(TabSettings::default()));
        let (dock, skin) = {
            let (editor, tabs) = (cx.weak_entity(), tab_settings.clone());
            let mut skin = None;
            let dock = cx.new(|cx| {
                let inner = DockSkin::new(cx);
                skin = Some(inner.clone());
                let area = cx.weak_entity();
                let renderer = tab_bar::DocumentSkin { inner, area, editor, tabs };
                DockArea::new("editor", None, window, cx).with_renderer(Rc::new(renderer))
            });
            (dock, skin)
        };
        let Some(skin) = skin else { unreachable!("DockSkin::new runs inside the constructor") };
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

        // Moving tabs between groups changes the layout that the session saves.
        let layout = cx.subscribe(&dock, |_, _, event: &DockEvent, cx| {
            if matches!(event, DockEvent::LayoutChanged) {
                cx.notify();
            }
        });
        let [a, b, c, d, e, f, g] = subscriptions;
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
            views: Vec::new(),
            active: None,
            recent: Vec::new(),
            tab_settings,
            _subscriptions: [a, b, c, d, e, f, g, layout],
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
        self.tab_settings.set(settings.tabs);
        self.dock.update(cx, |_, cx| cx.notify());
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

    pub fn set_dir(
        &mut self,
        path: PathBuf,
        entries: Result<Vec<DirEntry>, SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.explorer.update(cx, |explorer, cx| explorer.set_dir(path, entries, cx));
    }
}
