//! Editor screen: solutions, tabbed documents, output and status bar.

pub mod api_browser;
mod attach;
mod blame;
mod bookmarks_panel;
mod breakpoint_settings;
mod breakpoints;
mod changes;
mod charts;
mod configs;
mod containers;
pub mod context_menu;
mod coverage;
mod data_bars;
mod debug;
mod debug_location;
mod diagnostics;
mod document;
mod endpoints;
mod explorer;
mod find;
mod git;
mod git_tabs;
mod groups;
pub mod guides;
pub mod hierarchy;
mod history_tools;
mod hot_reload;
mod immediate;
mod layout;
mod layout_state;
pub mod lens;
mod markdown_preview;
mod marks;
mod mirror;
mod modules;
mod multi_edit;
mod outline;
mod output;
mod packages;
mod panels;
mod parallel_stacks;
mod peek;
mod problems;
mod profiler;
mod pulls;
mod quick_find;
pub mod refactor_preview;
pub mod refactoring;
mod replace_preview;
mod response;
mod run_options;
mod sdk_picker;
pub mod semantic;
pub mod signature_help;
mod snippet_list;
pub mod snippet_manager;
pub mod solution_packages;
mod split;
mod startup;
mod tab_bar;
mod tab_menu;
mod table;
mod tabs;
mod task_list;
mod terminal;
mod tests;
mod threads;
mod variables;
mod view_panel;
mod visualizer;
pub mod visuals;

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
    editing::{replace::ReplacePlan, search::SearchQuery},
};

pub use crate::views::editorconfig::{EditorConfigEvent, EditorConfigPanel};
pub use crate::views::launch_profiles::{LaunchProfilesEvent, LaunchProfilesPanel};
pub use crate::views::project_properties::{ProjectPropertiesPanel, PropertiesEvent};
pub use crate::views::publish::{PublishEvent, PublishPanel, PublishState};
pub use api_browser::{ApiBrowser, ApiEvent, ApiScope, ApiView, LibrarySymbol};
pub use attach::{Attach, AttachPanel};
pub use bookmarks_panel::{BookmarksEvent, BookmarksPanel, Selected as BookmarkRow};
pub use breakpoint_settings::{BreakpointSettings, BreakpointSettingsEvent};
pub use breakpoints::{BreakpointList, BreakpointsEvent};
pub use containers::{ContainerTab, ContainersEvent, ContainersPanel};
pub use context_menu::{ExplorerCommand, Ready, Target, TargetKind};
pub use coverage::{CoverageEvent, CoveragePanel};
pub use data_bars::{MarkdownBar, SchemaBar};
pub use debug::{DebugPanel, DebugPanelKind};
pub use diagnostics::DiagnosticsPanel;
pub use document::{
    ConflictChoice, DocumentEvent, DocumentPanel, FindElsewhere, Geometry, OverviewLines,
    SaveProblem, geometry, scroll_for,
};
pub use endpoints::{EndpointsEvent, EndpointsPanel};
pub use explorer::{
    Clip, ExplorerEvent, ExplorerPanel, FilterRequest, NamePlace, NameRequest, OnName, Only,
};
pub use find::{FindEvent, FindPanel};
pub use git::{
    AfterCommit, Blocked, CommitRequest, DiffPanel, DiffSource, GitEvent, GitPanel, MergePanel,
    change_color,
};
pub use git_tabs::GitSource;
pub use groups::DocumentTab;
pub use hierarchy::{HierarchyEvent, HierarchyPanel};
pub use history_tools::ResetUndo;
pub use hot_reload::HotReloadNotice;
pub use markdown_preview::MarkdownPreview;
pub use modules::{ModuleList, RevealFile};
pub use output::{OutputEvent, OutputPanel, OutputSource};
pub use packages::{PackagesEvent, PackagesPanel};
pub use parallel_stacks::ParallelStacksPanel;
pub use peek::{PeekEvent, PeekSource, PeekView};
pub use problems::{ProblemsEvent, ProblemsPanel};
pub use profiler::{ProfilerEvent, ProfilerPanel, Recording, Stage};
pub use quick_find::{QuickFind, QuickFindEvent, QuickScope, QuickStatus};
pub use refactor_preview::{RefactorPreview, RefactorPreviewEvent, RefactorRow};
pub use refactoring::RefactorRequest;
pub use response::ResponsePanel;
pub use solution_packages::{SolutionPackagesEvent, SolutionPackagesPanel, SolutionTab};
pub use tab_menu::TabCommand;
pub use task_list::{ScopeContext, TaskColumn, TaskListPanel, TaskRow, TaskScope, TasksEvent};
pub use terminal::{TerminalCommand, TerminalEvent, TerminalPanel};
pub use tests::{TestResultPanel, TestsEvent, TestsPanel};
pub use threads::ThreadList;
pub use variables::VariableTree;
pub use view_panel::DocumentViewPanel;
pub use visualizer::{ExportCsv, VisualizerPanel};

use crate::{
    integrations::{debugger::Debugger, diagnostics::Diagnostics},
    theme::ui_px,
    views::{
        git_repository::{ComparePanel, GitRepositoryPanel},
        git_settings::GitSettingsPanel,
    },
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
    /// Open with a single click or from a search, which may use the preview tab.
    Preview(PathBuf, Option<(u32, u32)>, OpenSource),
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
    /// "Fechar todos…": asks once about the unsaved ones.
    CloseMany(Vec<Entity<DocumentPanel>>),
    /// Something to do from the error list.
    Problems(ProblemsEvent),
    /// Asked from the code in use.
    Refactor(RefactorRequest),
    /// "Aplicar" or "Cancelar" in the preview of a refactoring.
    RefactorPreview(RefactorPreviewEvent),
    Terminal(Entity<TerminalPanel>, TerminalEvent),
    Log(String),
    Tests(TestsEvent),
    Git(GitEvent),
    Edited(Entity<DocumentPanel>),
    /// "Comparar com a versão salva" in the tab's or the editor's menu.
    CompareWithSaved(Entity<DocumentPanel>),
    /// A Git command of the tab's or the editor's menu.
    DocumentGit(Entity<DocumentPanel>, DocumentGit),
    /// "Anotar a revisão anterior".
    OpenRevision(olaria_core::vcs::git::Revision),
    /// "Prévia lado a lado" of a Markdown document.
    MarkdownPreview(Entity<DocumentPanel>),
    /// The cursor moved in this tab: a long jump goes to the navigation history.
    CursorMoved(Entity<DocumentPanel>),
    /// Lines added or removed in a file: line, removed, added.
    LinesChanged(PathBuf, u32, u32, u32),
    /// The user switched to another tab.
    Left(Entity<DocumentPanel>),
    ResolveSave(Entity<DocumentPanel>, ConflictChoice),
    Zoom(bool),
    /// A command of the "Soluções" tree, from its menu or its shortcut.
    ExplorerCommand(ExplorerCommand, Target),
    /// Send the request on this line of the document.
    SendRequest(Entity<DocumentPanel>, usize),
    /// The designer of an `.editorconfig` asks for something.
    EditorConfig(Entity<EditorConfigPanel>, EditorConfigEvent),
    /// Something changed on the properties tab of a project.
    ProjectProperties(Entity<ProjectPropertiesPanel>, PropertiesEvent),
    Publish(Entity<PublishPanel>, PublishEvent),
    LaunchProfiles(Entity<LaunchProfilesPanel>, LaunchProfilesEvent),
    Endpoints(EndpointsEvent),
    Containers(ContainersEvent),
    /// The tree's search or filter: compute it in the background. `None`: nothing to compute.
    ExplorerFilter(Option<FilterRequest>),
    /// "Mostrar todos os arquivos" changed: it is kept in the session.
    ExplorerShowAll,
    /// A peek inside a tab shows this code.
    PeekShown(Entity<DocumentPanel>),
    /// The code peeked in this tab was edited, and its file has no tab.
    PeekEdited(Entity<DocumentPanel>),
    /// Something to do from the "Hierarquia" window.
    Hierarchy(HierarchyEvent),
    /// Something to do from the Bookmarks window.
    Bookmarks(BookmarksEvent),
    /// Something to do from the Task List.
    Tasks(TasksEvent),
    /// "Exportar CSV" of a visualizer: the name suggested and the contents.
    ExportCsv(String, String),
    /// Export or import the breakpoints.
    Breakpoints(BreakpointsEvent),
    /// Debug a process that is running.
    Attach(olaria_core::support::processes::Process),
    /// Something to do from "Criador de Perfil".
    Profiler(Entity<ProfilerPanel>, ProfilerEvent),
    /// Something to do from Class View or the Object Browser.
    Api(Entity<ApiBrowser>, ApiEvent),
}

/// What Git can say about a document (OLARIA-059).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentGit {
    Blame,
    History,
    SelectionHistory,
    /// "Comparar com Não Modificado".
    Unmodified,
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
    diagnostics: Entity<Diagnostics>,
    diagnostics_panel: Option<gpui_kit::WeakEntity<DiagnosticsPanel>>,
    profiler: Option<(gpui_kit::WeakEntity<ProfilerPanel>, Subscription)>,
    coverage: Option<(gpui_kit::WeakEntity<CoveragePanel>, Subscription)>,
    endpoints: Option<(gpui_kit::WeakEntity<EndpointsPanel>, Subscription)>,
    containers: Option<(gpui_kit::WeakEntity<ContainersPanel>, Subscription)>,
    debug_panels: Vec<(Entity<DebugPanel>, [Subscription; 2])>,
    dock: Entity<DockArea>,
    explorer: Entity<ExplorerPanel>,
    output: Entity<OutputPanel>,
    find: Entity<FindPanel>,
    problems: Entity<ProblemsPanel>,
    tests: Entity<TestsPanel>,
    git: Entity<GitPanel>,
    /// "Repositório Git", while its tab is open, and what it shows.
    git_repository: Option<(Entity<GitRepositoryPanel>, Subscription)>,
    git_settings: Option<(Entity<GitSettingsPanel>, Subscription)>,
    /// The remotes and who keeps the passwords, as last read.
    git_configuration: olaria_core::vcs::git::Configuration,
    git_source: Option<GitSource>,
    diff: Option<(Entity<DiffPanel>, Subscription)>,
    merges: Vec<(Entity<MergePanel>, Subscription)>,
    /// The comparison of two points of the history.
    range: Option<(Entity<ComparePanel>, Subscription)>,
    pulls: pulls::Pulls,
    /// Leaves by itself when the time is up.
    reset_undo: Option<(ResetUndo, Rc<gpui_kit::Task<()>>)>,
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
    hot_notice: Option<HotReloadNotice>,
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
    publishes: Vec<(Entity<PublishPanel>, Subscription)>,
    launch_profiles: Vec<(Entity<LaunchProfilesPanel>, Subscription)>,
    editorconfigs: Vec<(Entity<EditorConfigPanel>, Subscription)>,
    documents: Vec<(Entity<DocumentPanel>, [Subscription; 2])>,
    /// "Nova Janela" tabs.
    views: Vec<(Entity<DocumentViewPanel>, Subscription)>,
    active: Option<Entity<DocumentPanel>>,
    /// Document tabs, most recently used first.
    recent: Vec<PanelId>,
    /// Read by the tab bar as it draws.
    tab_settings: Rc<Cell<TabSettings>>,
    /// The last replacement in files, while "Desfazer" can bring it back.
    replace_undo: Option<SharedString>,
    /// Places of "Navegar para trás" and "Navegar para frente", the nearest first.
    navigation: (Vec<SharedString>, Vec<SharedString>),
    /// Bookmarks and the Task List.
    marks: marks::Marks,
    /// "Exibição de Classes" and "Pesquisador de Objetos".
    apis: api_browser::ApiPanels,
    /// The open visualizers of the debugger.
    visualizers: Vec<(gpui_kit::WeakEntity<VisualizerPanel>, Subscription)>,
    /// "Anexar ao Processo", while its tab is open.
    /// "Pilhas Paralelas", if it was opened.
    parallel_stacks: Option<gpui_kit::WeakEntity<ParallelStacksPanel>>,
    attach: Option<(gpui_kit::WeakEntity<AttachPanel>, Subscription)>,
    /// The open Markdown previews.
    previews: Vec<gpui_kit::WeakEntity<MarkdownPreview>>,
    _subscriptions: [Subscription; 9],
}

impl EventEmitter<EditorEvent> for EditorView {}

impl EditorView {
    /// The lists of the toolbar's navigation buttons.
    pub fn set_navigation(
        &mut self,
        back: Vec<SharedString>,
        forward: Vec<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if self.navigation != (back.clone(), forward.clone()) {
            self.navigation = (back, forward);
            cx.notify();
        }
    }

    pub fn new(
        solution: Solution,
        debugger: Entity<Debugger>,
        diagnostics: Entity<Diagnostics>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let explorer = cx.new(|cx| ExplorerPanel::new(solution.clone(), window, cx));
        let output = cx.new(OutputPanel::new);
        let find = cx.new(|cx| FindPanel::new(solution.root.clone(), window, cx));
        let problems = cx.new(|cx| ProblemsPanel::new(solution.root.clone(), window, cx));
        let tests = cx.new(|cx| TestsPanel::new(window, cx));
        let test_result = cx.new(|cx| TestResultPanel::new(tests.clone(), cx));
        let git = cx.new(|cx| GitPanel::new(window, cx));
        let tokens = olaria_core::editing::tasks::default_tokens();
        let marks = marks::Marks::new(solution.root.clone(), tokens, window, cx);
        let subscriptions = [
            // The branches also drop from the status bar.
            cx.observe(&git, |_, _, cx| cx.notify()),
            cx.subscribe(&git, |_, _, event: &GitEvent, cx| {
                cx.emit(EditorEvent::Git(event.clone()));
            }),
            cx.subscribe(&tests, |_, _, event: &TestsEvent, cx| {
                cx.emit(EditorEvent::Tests(event.clone()));
            }),
            cx.subscribe(&output, |_, _, event: &OutputEvent, cx| {
                let OutputEvent::Open(path, position) = event;
                cx.emit(EditorEvent::OpenAt(path.clone(), *position));
            }),
            cx.observe(&debugger, |_, _, cx| cx.notify()),
            cx.subscribe(&problems, |_, _, event: &ProblemsEvent, cx| {
                cx.emit(match event {
                    ProblemsEvent::Open(path, position) => {
                        EditorEvent::OpenAt(path.clone(), *position)
                    }
                    event => EditorEvent::Problems(event.clone()),
                });
            }),
            cx.subscribe_in(&explorer, window, |this, _, event: &ExplorerEvent, window, cx| {
                cx.emit(match event {
                    ExplorerEvent::LoadDir(path) => EditorEvent::LoadDir(path.clone()),
                    ExplorerEvent::OpenFile(path) => EditorEvent::OpenFile(path.clone()),
                    ExplorerEvent::Preview(path) => {
                        EditorEvent::Preview(path.clone(), None, OpenSource::Explorer)
                    }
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
                    FindEvent::Open(path, position) => {
                        EditorEvent::Preview(path.clone(), Some(*position), OpenSource::Find)
                    }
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
                .panel_view(panel_handle(test_result.clone()), cx);
            dock.set_dock(DockPlacement::Bottom, output, window, cx);
            dock.set_dock_size(DockPlacement::Bottom, ui_px(200., cx), window, cx);
        });

        // Moving tabs between groups changes the layout that the session saves.
        let layout = cx.subscribe(&dock, |_, _, event: &DockEvent, cx| {
            if matches!(event, DockEvent::LayoutChanged) {
                cx.notify();
            }
        });
        let [a, b, c, d, e, f, g, h] = subscriptions;
        Self {
            solution,
            debugger,
            diagnostics,
            diagnostics_panel: None,
            profiler: None,
            coverage: None,
            endpoints: None,
            containers: None,
            debug_panels: Vec::new(),
            dock,
            explorer,
            output,
            find,
            problems,
            tests,
            git,
            git_repository: None,
            git_settings: None,
            git_configuration: Default::default(),
            git_source: None,
            diff: None,
            merges: Vec::new(),
            range: None,
            pulls: pulls::Pulls::default(),
            reset_undo: None,
            test_result,
            response: None,
            language: SharedString::default(),
            run_options: RunOptions::default(),
            run_choice: RunChoice::default(),
            configurations: None,
            sdk: None,
            busy: None,
            note: None,
            hot_notice: None,
            undo: None,
            running: false,
            running_outside: false,
            settings: Settings::default(),
            terminals: Vec::new(),
            packages: None,
            solution_packages: None,
            properties: Vec::new(),
            publishes: Vec::new(),
            launch_profiles: Vec::new(),
            editorconfigs: Vec::new(),
            documents: Vec::new(),
            views: Vec::new(),
            active: None,
            recent: Vec::new(),
            tab_settings,
            replace_undo: None,
            navigation: Default::default(),
            marks,
            apis: Default::default(),
            visualizers: Vec::new(),
            attach: None,
            parallel_stacks: None,
            previews: Vec::new(),
            _subscriptions: [a, b, c, d, e, f, g, h, layout],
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
        let changed_blame = settings.git.inline_blame != self.settings.git.inline_blame;
        let changed_editor = settings.editor != self.settings.editor;
        let options = settings.debugger;
        self.debugger.update(cx, |debugger, cx| debugger.set_options(options, cx));
        let tokens = settings.task_tokens.clone();
        self.marks.tasks.update(cx, |tasks, cx| tasks.set_tokens(tokens, cx));
        self.tab_settings.set(settings.tabs);
        self.dock.update(cx, |_, cx| cx.notify());
        self.settings = settings;
        self.refresh_git_settings(cx);
        if changed_editor {
            let options = self.settings.editor.clone();
            for panel in self.documents().cloned().collect::<Vec<_>>() {
                panel.update(cx, |panel, cx| panel.set_visual_options(&options, window, cx));
            }
        }
        if changed_blame {
            let on = self.settings.git.inline_blame;
            for panel in self.documents().cloned().collect::<Vec<_>>() {
                panel.update(cx, |panel, cx| panel.set_inline_blame(on, cx));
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
