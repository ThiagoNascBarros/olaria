//! The Olaria window: wires the screens' events to the backend.

mod apis;
mod attach;
mod autosave;
mod branches;
mod breakpoints;
mod build_actions;
mod cleanup;
mod clipboard;
mod closing;
mod compare;
mod configs;
mod containers;
mod debug;
mod debugger_actions;
mod definitions;
mod delete;
mod dependencies;
mod diagnostics;
mod documents;
mod editorconfig;
mod endpoints;
mod explorer_filter;
mod file_history;
mod files;
mod git;
mod go_to_all;
mod history;
mod hot_reload;
mod language;
mod language_options;
mod launch_profiles;
mod marks;
mod merging;
mod moving;
mod navigation;
mod network;
mod new_folder;
mod new_item;
mod new_project;
mod packages;
mod preferences;
mod problems;
mod project_actions;
mod project_properties;
mod publish;
mod pulls;
mod refactor;
mod rename;
mod render;
mod replace;
mod run;
mod run_to;
mod sdk;
mod session;
mod solution_projects;
mod start;
mod startup;
mod test_actions;
mod testing;
mod unloading;
mod window_menu;

use std::{
    collections::HashMap,
    sync::{Arc, atomic::AtomicBool},
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, SharedString, Subscription,
    Task, Window,
    component::{WindowExt as _, notification::Notification},
};
use olaria_core::{
    config::{
        recent::RecentStore,
        session::{Session, SessionStore},
        settings::{AppDirs, Settings},
    },
    dotnet::Dotnet,
    terminal::SystemTerminal,
};

use crate::{
    integrations::language::{CSharp, LanguageStatus},
    menus, theme,
    views::{
        clone::CloneView,
        connection::ConnectionView,
        editor::{EditorEvent, EditorView},
        go_to_all::GoToAll as GoToAllView,
        go_to_line::GoToLine as GoToLineView,
        menu_bar::MenuBar,
        new_project::NewProjectView,
        start::StartView,
    },
};
use git::GitState;
use run::RunState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Start,
    NewProject,
    Editor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unsaved {
    Save,
    Discard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Conflict {
    Overwrite,
    Reload,
}

struct Open<T> {
    view: Entity<T>,
    _subscription: Subscription,
    session_observer: Option<Subscription>,
}

pub struct Workspace {
    dirs: AppDirs,
    dotnet: Dotnet,
    recents: RecentStore,
    /// Counts list reads, so a late one does not replace the newest.
    recents_revision: u64,
    settings: Settings,
    screen: Screen,
    menu_bar: Entity<MenuBar>,
    /// System terminal, looked up once.
    system_terminal: Option<SystemTerminal>,
    /// The last process the debugger was attached to.
    attached: Option<olaria_core::debug::reattach::Attached>,
    auto_saves: autosave::Scheduled,
    start: Entity<StartView>,
    new_project: Option<Open<NewProjectView>>,
    editor: Option<Open<EditorView>>,
    language: Option<(Entity<CSharp>, [Subscription; 2])>,
    /// CSS, HTML, JavaScript and TypeScript (OLARIA-069).
    web: Option<(Entity<crate::integrations::language::WebLanguages>, Subscription)>,
    /// The `docker` program; the tests put a fake one here.
    docker: olaria_core::docker::Docker,
    run: RunState,
    git: GitState,
    connection: network::Connection,
    clone_view: Option<Open<CloneView>>,
    profiling: diagnostics::Profiling,
    go_to_all: Option<Open<GoToAllView>>,
    go_to_line: Option<Open<GoToLineView>>,
    /// "Ir para Tudo"'s questions to the C# server and where to go back to on Escape.
    go_to: go_to_all::GoToState,
    /// Navigate backward and forward.
    navigation: navigation::Navigation,
    /// The Task List's scan of the solution and of edited files.
    task_scan: marks::TaskScan,
    /// The comparison being made; a newer one replaces it.
    comparing: Option<Task<()>>,
    /// "Adicionar novo item" while it is open.
    new_item: Option<Open<crate::views::new_item::NewItemView>>,
    /// The preview being planned; a newer one drops it, so only the last answer is shown.
    new_item_preview: Option<Task<()>>,
    /// Cancels the previous search when another one starts.
    search_cancel: Arc<AtomicBool>,
    /// The last replacement in files, to undo.
    replace: replace::ReplaceState,
    /// The solution tree's search and filters.
    tree_search: explorer_filter::TreeSearch,
    /// Class View and the Object Browser.
    apis: apis::ApiState,
    templates: new_project::Templates,
    dependencies: dependencies::DependencyState,
    configs: configs::ConfigState,
    /// The search of "NuGet - Solução"; a new one replaces it.
    packages_search: Option<gpui_kit::Task<()>>,
    /// "Gerenciador de Referências" while it is open.
    reference_manager:
        Option<(Entity<crate::views::reference_manager::ReferenceManager>, Subscription)>,
    sessions: SessionStore,
    last_session: Session,
    /// Scheduled session save.
    session_task: Option<Task<()>>,
    /// One save at a time: two saves of the same file would see each other as an external change.
    save_lock: Arc<async_lock::Mutex<()>>,
    /// Preferences as they are on disk.
    saved_settings: Arc<async_lock::Mutex<Settings>>,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 5],
}

impl Workspace {
    pub fn new(dirs: AppDirs, dotnet: Dotnet, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = cx.new(|cx| StartView::new(dirs.home.clone(), window, cx));
        let connection = cx.new(|cx| ConnectionView::new(window, cx));
        let subscriptions = [
            cx.subscribe_in(&connection, window, Self::on_connection_event),
            cx.subscribe_in(&start, window, Self::on_start_event),
            // A focused panel can leave the screen, and with no focus no shortcut or button works.
            cx.on_focus_lost(window, |this, window, cx| this.focus_handle.focus(window, cx)),
            cx.observe_window_appearance(window, |this, window, cx| {
                theme::apply(&this.settings, window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    let dirty = this.dirty(cx);
                    this.auto_save_now(dirty, window, cx);
                }
                if window.is_window_active()
                    && let Some(editor) = &this.editor
                {
                    let explorer = editor.view.read(cx).explorer().clone();
                    explorer.update(cx, |explorer, cx| explorer.reload(cx));
                    this.refresh(cx);
                    cx.spawn_in(window, async move |this, cx| {
                        Self::reload_changed(&this, cx).await;
                    })
                    .detach();
                }
            }),
        ];
        let this = cx.weak_entity();
        let workspace = this.clone();
        window.on_window_should_close(cx, move |window, cx| {
            workspace.update(cx, |this, cx| this.allow_close(window, cx)).unwrap_or(true)
        });

        // Read before the first frame so the window does not flash with the wrong theme.
        let (settings, error) = match Settings::load(&dirs.settings_file()) {
            Ok(settings) => (settings, None),
            Err(error) => (Settings::default(), Some(error)),
        };
        theme::apply(&settings, window, cx);
        crate::integrations::snippets::install(dirs.snippets_dir(), cx);
        if let Some(error) = error {
            notify_error(format!("Não foi possível ler as preferências: {error}"), window, cx);
        }

        let menu_bar = cx.new(|_| {
            let this = this.clone();
            MenuBar::new(menus::NAMES.to_vec(), move |cx| {
                let state = this.read_with(cx, |this, cx| this.menu_state(cx));
                menus::definitions(&state.unwrap_or_default(), cx)
            })
        });
        let saved_settings = Arc::new(async_lock::Mutex::new(settings.clone()));
        let mut this = Self {
            sessions: SessionStore::new(dirs.sessions_dir()),
            recents: RecentStore::new(dirs.recent_file()),
            apis: apis::ApiState::default(),
            templates: new_project::Templates::new(dirs.recent_templates_file()),
            dependencies: Default::default(),
            configs: Default::default(),
            packages_search: None,
            reference_manager: None,
            recents_revision: 0,
            dirs,
            dotnet,
            settings,
            screen: Screen::Start,
            menu_bar,
            system_terminal: SystemTerminal::find(),
            attached: None,
            auto_saves: HashMap::new(),
            start,
            new_project: None,
            editor: None,
            language: None,
            web: None,
            docker: olaria_core::docker::Docker::default(),
            run: RunState::default(),
            git: GitState::default(),
            connection: network::Connection::new(connection),
            clone_view: None,
            profiling: Default::default(),
            go_to_all: None,
            go_to_line: None,
            go_to: Default::default(),
            navigation: Default::default(),
            task_scan: Default::default(),
            comparing: None,
            new_item: None,
            new_item_preview: None,
            search_cancel: Arc::default(),
            replace: replace::ReplaceState::default(),
            tree_search: explorer_filter::TreeSearch::default(),
            last_session: Session::default(),
            session_task: None,
            save_lock: Arc::default(),
            saved_settings,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.focus_handle.focus(window, cx);
        this.refresh_recents(window, cx);
        this
    }

    /// Looks for what changed on disk outside Olaria.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.discover_tests(cx);
        self.refresh_git(cx);
        self.refresh_dependencies(cx);
    }

    pub fn editor(&self) -> Option<&Entity<EditorView>> {
        self.editor.as_ref().map(|editor| &editor.view)
    }

    pub fn language_status(&self, cx: &App) -> Option<LanguageStatus> {
        Some(self.language.as_ref()?.0.read(cx).status().clone())
    }

    /// Error list codes, for the tests.
    pub fn problem_codes(&self, cx: &App) -> Vec<String> {
        let Some(editor) = self.editor() else { return Vec::new() };
        editor.read(cx).problems().read(cx).codes()
    }

    pub fn new_project(&self) -> Option<&Entity<NewProjectView>> {
        self.new_project.as_ref().map(|open| &open.view)
    }

    fn show(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>) {
        self.screen = screen;
        let solution = self.editor().map(|editor| editor.read(cx).solution().name.clone());
        window.set_window_title(&match solution {
            Some(name) if screen == Screen::Editor => format!("{name} - Olaria"),
            _ => "Olaria".to_owned(),
        });
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    // Start

    // Create project

    // Editor

    fn on_editor_event(
        &mut self,
        editor: &Entity<EditorView>,
        event: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditorEvent::LoadDir(path) => self.load_dir(editor, path.clone(), cx),
            EditorEvent::ExplorerFilter(request) => {
                self.filter_explorer(editor, request.clone(), cx);
            }
            EditorEvent::ExplorerShowAll => self.schedule_session_save(cx),
            EditorEvent::OpenFile(path) => self.open_file(editor, path.clone(), None, window, cx),
            EditorEvent::ExplorerCommand(command, target) => {
                self.on_explorer_command(editor, *command, target.clone(), window, cx);
            }
            EditorEvent::OpenAt(path, position) => {
                self.open_file(editor, path.clone(), Some(*position), window, cx);
            }
            EditorEvent::Terminal(panel, event) => self.on_terminal_event(panel, event, window, cx),
            EditorEvent::SendRequest(panel, line) => self.send_request(panel, *line, window, cx),
            EditorEvent::Edited(panel) => {
                self.on_document_edited(panel, window, cx);
                self.rescan_tasks_of(panel, cx);
                let path = panel.read(cx).document().path().to_path_buf();
                self.on_problem_file_edited(&path, cx);
            }
            EditorEvent::DocumentGit(panel, command) => {
                self.on_document_git(editor, panel, *command, window, cx);
            }
            EditorEvent::OpenRevision(revision) => {
                self.open_revision(editor, revision.clone(), window, cx);
            }
            EditorEvent::CompareWithSaved(panel) => self.compare_with_saved(panel, window, cx),
            EditorEvent::MarkdownPreview(panel) => editor.update(cx, |editor, cx| {
                editor.show_markdown_preview(panel, window, cx);
            }),
            EditorEvent::PeekShown(code) => self.attach_language_to_peek(code, cx),
            EditorEvent::PeekEdited(around) => {
                let tab = editor.update(cx, |editor, cx| editor.open_peeked(around, window, cx));
                if let Some(tab) = tab {
                    self.attach_language(&tab, cx);
                }
            }
            EditorEvent::Breakpoints(event) => self.on_breakpoints_event(event, window, cx),
            EditorEvent::Profiler(panel, event) => self.on_profiler_event(panel, event, window, cx),
            EditorEvent::Attach(process) => self.attach(process, window, cx),
            EditorEvent::ExportCsv(name, text) => {
                self.export_csv(name, text.clone(), window, cx);
            }
            EditorEvent::Hierarchy(event) => self.on_hierarchy_event(editor, event, window, cx),
            EditorEvent::Api(view, event) => self.on_api_event(editor, view, event, window, cx),
            EditorEvent::Bookmarks(event) => self.on_bookmarks_event(event, window, cx),
            EditorEvent::Tasks(event) => self.on_tasks_event(event, window, cx),
            EditorEvent::CursorMoved(panel) => self.on_cursor_moved(panel, cx),
            EditorEvent::LinesChanged(path, line, removed, added) => {
                self.navigation.history.adjust(path, *line, *removed, *added);
            }
            EditorEvent::Left(panel) => self.auto_save_now(vec![panel.clone()], window, cx),
            EditorEvent::ResolveSave(panel, choice) => {
                self.resolve_save_problem(panel, *choice, window, cx);
            }
            EditorEvent::Zoom(larger) => self.step_zoom(*larger, window, cx),
            EditorEvent::Git(event) => self.on_git_event(editor, event, window, cx),
            EditorEvent::Tests(event) => self.on_tests_event(editor, event, window, cx),
            EditorEvent::Log(line) => {
                self.log(crate::views::editor::OutputSource::Packages, line.clone(), cx);
            }
            EditorEvent::UndoReference => self.undo_reference(editor, window, cx),
            EditorEvent::SolutionPackages(event) => {
                self.on_solution_packages_event(event.clone(), window, cx);
            }
            EditorEvent::SdkChosen(version) => {
                self.choose_sdk(editor, version.clone(), window, cx);
            }
            EditorEvent::ConfigChosen => self.on_config_chosen(cx),
            EditorEvent::ConfigManager => self.show_config_manager(window, cx),
            EditorEvent::Problems(event) => self.on_problems_event(event, window, cx),
            EditorEvent::Refactor(request) => self.on_refactor_request(request, window, cx),
            EditorEvent::RefactorPreview(event) => self.on_refactor_preview(event, window, cx),
            EditorEvent::Search(query, scope) => self.search(editor, query.clone(), *scope, cx),
            EditorEvent::PreviewReplace { query, replacement, scope } => {
                self.preview_replace(editor, query.clone(), replacement.clone(), *scope, cx);
            }
            EditorEvent::ApplyReplace(plan) => self.apply_replace(editor, plan.clone(), window, cx),
            EditorEvent::UndoReplace => self.undo_replace(window, cx),
            EditorEvent::FindElsewhere(panel, next) => {
                self.find_elsewhere(editor, panel, next.clone(), window, cx);
            }
            EditorEvent::ReplaceInFiles { query, replacement, scope } => {
                editor.update(cx, |editor, cx| {
                    editor.show_replace_preview(query, replacement, *scope, window, cx);
                });
            }
            EditorEvent::CloseRequested(panel) => self.close_document(panel.clone(), window, cx),
            EditorEvent::CloseMany(panels) => self.close_documents(panels.clone(), window, cx),
            EditorEvent::Preview(path, position, source) => {
                self.preview_file(editor, path.clone(), *position, *source, window, cx);
            }
            EditorEvent::EditorConfig(panel, event) => {
                self.on_editorconfig_event(editor, panel, event, window, cx);
            }
            EditorEvent::Publish(panel, event) => self.on_publish_event(panel, event, window, cx),
            EditorEvent::LaunchProfiles(panel, event) => {
                self.on_launch_profiles_event(editor, panel, event, window, cx);
            }
            EditorEvent::Endpoints(event) => self.on_endpoints_event(editor, event, window, cx),
            EditorEvent::Containers(event) => self.on_containers_event(event, cx),
            EditorEvent::ProjectProperties(panel, event) => {
                self.on_properties_event(editor, panel, event, window, cx);
            }
        }
    }

    // Language

    /// Writes a line to the "Saída" (Output) panel.
    fn log(
        &mut self,
        source: crate::views::editor::OutputSource,
        line: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.editor() {
            editor.read(cx).output().clone().update(cx, |output, cx| output.push(source, line, cx));
        }
    }

    // Appearance
}

fn notify_error(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(message).autohide(false), cx);
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
