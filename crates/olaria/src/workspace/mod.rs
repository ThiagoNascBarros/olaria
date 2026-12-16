//! A janela da Olaria: liga os eventos das telas ao backend.

mod autosave;
mod debug;
mod git;
mod run;
mod testing;

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui_kit::{
    App, AppContext as _, AsyncWindowContext, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, PathPromptOptions,
    Render, SharedString, Styled as _, Subscription, Task, WeakEntity, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _, TitleBar, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dock::DockPlacement,
        h_flex,
        notification::Notification,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use jiff::Timestamp;
use olaria_core::{
    config::{
        recent::RecentStore,
        session::{OpenDocument, Session, SessionStore, Unsaved as UnsavedText},
        settings::{AppDirs, AutoSave, Settings, ThemeChoice},
    },
    dotnet::{
        Dotnet,
        project::{Layout, NewProject as ProjectRequest},
        solution::{Solution, SolutionError, list_dir},
    },
    editing::{
        document::{Document, DocumentError, IfChanged},
        editorconfig::EditorStyle,
        edits,
        search::{self, SearchQuery},
    },
    language::csharp::uri_to_path,
    terminal::SystemTerminal,
};

use git::GitState;
use run::{BuildKind, RunState};

use crate::{
    actions::{
        Build, Clean, CloseDocument, CloseSolution, Debug, DecreaseScale, EditCondition,
        FindInFiles, FindReferences, FormatDocument, GoToFile, IncreaseScale, ManagePackages,
        NewProject, NewTerminal, OpenFolder, OpenProject, Pause, Quit, Rebuild, RenameSymbol,
        ResetScale, Run, RunOutside, RunTests, Save, SaveAll, SendRequest, SetAppScale,
        SetAutoSave, SetEditorZoom, ShowGit, ShowHistory, ShowProblems, ShowTests, StepInto,
        StepOut, StepOver, Stop, ToggleBreakpoint, ToggleExplorer, ToggleOutput, UseDarkTheme,
        UseLightTheme, UseSystemTheme, Watch, ZoomEditorIn, ZoomEditorOut,
    },
    assets::AppIcon,
    debugger::Debugger,
    dialogs::{Choice, Tone, ask, ask_text},
    language::{CSharp, FileEdits, LanguageEvent, LanguageStatus, OpenTexts},
    menus::{self, MenuState},
    theme::{self, APP_SCALES, EDITOR_ZOOM_RANGE, ui},
    views::{
        display_path,
        editor::{DocumentPanel, EditorEvent, EditorView},
        go_to_file::{FileEntry, GoToFile as GoToFileView, GoToFileEvent},
        logo,
        menu_bar::MenuBar,
        new_project::{CreateStatus, NewProjectEvent, NewProjectView},
        start::{StartEvent, StartView},
    },
};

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
    /// Conta as leituras da lista, para uma que termine atrasada não trocar a mais nova.
    recents_revision: u64,
    settings: Settings,
    screen: Screen,
    menu_bar: Entity<MenuBar>,
    /// Terminal do sistema, procurado uma vez.
    system_terminal: Option<SystemTerminal>,
    auto_saves: autosave::Scheduled,
    start: Entity<StartView>,
    new_project: Option<Open<NewProjectView>>,
    editor: Option<Open<EditorView>>,
    language: Option<(Entity<CSharp>, [Subscription; 2])>,
    run: RunState,
    git: GitState,
    go_to_file: Option<Open<GoToFileView>>,
    /// Interrompe a busca anterior quando outra começa.
    search_cancel: Arc<AtomicBool>,
    sessions: SessionStore,
    last_session: Session,
    /// Gravação de sessão agendada.
    session_task: Option<Task<()>>,
    /// Uma gravação por vez: duas do mesmo arquivo veriam uma à outra como mudança externa.
    save_lock: Arc<async_lock::Mutex<()>>,
    /// Preferências como estão no disco.
    saved_settings: Arc<async_lock::Mutex<Settings>>,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 4],
}

impl Workspace {
    pub fn new(dirs: AppDirs, dotnet: Dotnet, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = cx.new(|cx| StartView::new(dirs.home.clone(), window, cx));
        let subscriptions = [
            cx.subscribe_in(&start, window, Self::on_start_event),
            // Um painel com o foco pode sair da tela, e sem foco nenhum atalho ou botão funciona.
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

        // Lido antes do primeiro quadro para a janela não piscar com o tema errado.
        let (settings, error) = match Settings::load(&dirs.settings_file()) {
            Ok(settings) => (settings, None),
            Err(error) => (Settings::default(), Some(error)),
        };
        theme::apply(&settings, window, cx);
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
            recents_revision: 0,
            dirs,
            dotnet,
            settings,
            screen: Screen::Start,
            menu_bar,
            system_terminal: SystemTerminal::find(),
            auto_saves: HashMap::new(),
            start,
            new_project: None,
            editor: None,
            language: None,
            run: RunState::default(),
            git: GitState::default(),
            go_to_file: None,
            search_cancel: Arc::default(),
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

    /// Procura o que mudou no disco fora da Olaria.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.discover_tests(cx);
        self.refresh_git(cx);
    }

    pub fn editor(&self) -> Option<&Entity<EditorView>> {
        self.editor.as_ref().map(|editor| &editor.view)
    }

    pub fn language_status(&self, cx: &App) -> Option<LanguageStatus> {
        Some(self.language.as_ref()?.0.read(cx).status().clone())
    }

    /// Códigos da lista de erros, para os testes.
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

    // Início

    fn on_start_event(
        &mut self,
        _: &Entity<StartView>,
        event: &StartEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            StartEvent::Open(path) => self.open_solution(path.clone(), window, cx),
            StartEvent::NewProject => self.show_new_project(window, cx),
            StartEvent::OpenProject => self.pick_and_open(false, window, cx),
            StartEvent::OpenFolder => self.pick_and_open(true, window, cx),
            StartEvent::SetPinned(path, pinned) => {
                let (path, pinned) = (path.clone(), *pinned);
                self.update_recents(move |recents| recents.set_pinned(&path, pinned), window, cx);
            }
            StartEvent::Remove(path) => {
                let path = path.clone();
                self.update_recents(move |recents| recents.remove(&path), window, cx);
            }
        }
    }

    fn refresh_recents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update_recents(|_| Ok(()), window, cx);
    }

    /// Aplica a mudança e relê a lista, tudo fora da thread da interface.
    fn update_recents(
        &mut self,
        change: impl FnOnce(&RecentStore) -> io::Result<()> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.recents_revision += 1;
        let revision = self.recents_revision;
        let recents = self.recents.clone();
        let task = cx.background_spawn(async move {
            change(&recents)?;
            recents.list()
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(_) if this.recents_revision != revision => {}
                Ok(entries) => this.start.update(cx, |start, cx| start.set_entries(entries, cx)),
                Err(error) => {
                    let message = format!("Não foi possível atualizar os recentes: {error}");
                    notify_error(message, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn pick_and_open(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: Some("Abrir".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = paths.await;
            this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        this.open_solution(path, window, cx);
                    }
                }
                Ok(Err(error)) => notify_error(format!("{error:#}"), window, cx),
                Ok(Ok(None)) | Err(_) => {}
            })
            .ok();
        })
        .detach();
    }

    /// Abre uma solução, um projeto ou uma pasta no lugar do que estiver aberto.
    pub fn open_solution(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            Self::load_solution(this, path, cx).await;
        })
        .detach();
    }

    async fn load_solution(
        this: WeakEntity<Self>,
        path: PathBuf,
        cx: &mut AsyncWindowContext,
    ) -> Option<Entity<EditorView>> {
        let solution = cx.background_spawn({
            let path = path.clone();
            async move { Solution::open(&path) }
        });
        let solution = match solution.await {
            Ok(solution) => solution,
            Err(SolutionError::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
                Self::offer_to_forget(this, path, cx).await;
                return None;
            }
            Err(error) => {
                cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
                return None;
            }
        };
        if !Self::confirm_unsaved(&this, cx).await {
            return None;
        }
        let editor = this.update_in(cx, |this, window, cx| {
            this.finish_session(cx);
            this.last_session = Session::default();
            let opened = solution.path.clone();
            this.update_recents(
                move |recents| recents.touch(&opened, Timestamp::now()),
                window,
                cx,
            );
            let debugger = cx.new(|_| Debugger::new(&this.dirs));
            let debugging = cx.subscribe_in(&debugger, window, Self::on_debugger_event);
            let editor = cx.new(|cx| EditorView::new(solution, debugger, window, cx));
            let subscription = cx.subscribe_in(&editor, window, Self::on_editor_event);
            // A árvore pede as primeiras pastas ao ser criada, antes desta inscrição existir.
            let explorer = editor.read(cx).explorer().clone();
            explorer.update(cx, |explorer, cx| explorer.reload(cx));
            this.editor = Some(Open {
                view: editor.clone(),
                _subscription: subscription,
                session_observer: None,
            });
            let settings = this.settings.clone();
            editor.update(cx, |editor, cx| editor.set_settings(settings, cx));
            this.run = RunState { _debugger: Some(debugging), ..RunState::default() };
            this.start_language(&editor, cx);
            this.discover_tests(cx);
            this.start_git(window, cx);
            this.show(Screen::Editor, window, cx);
            editor
        });
        let editor = editor.ok()?;
        if !Self::restore_session(&this, &editor, cx).await {
            // Sem o observador, a sessão que não pôde ser lida também não é sobrescrita.
            return Some(editor);
        }
        this.update(cx, |this, cx| {
            // Só agora: antes disso, a sessão guardada seria trocada por uma vazia.
            let observer = cx.observe(&editor, |this, _, cx| this.schedule_session_save(cx));
            // Outra solução pode ter sido aberta enquanto esta era restaurada.
            if let Some(open) = this.editor.as_mut().filter(|open| open.view == editor) {
                open.session_observer = Some(observer);
            }
        })
        .ok()?;
        Some(editor)
    }

    async fn offer_to_forget(this: WeakEntity<Self>, path: PathBuf, cx: &mut AsyncWindowContext) {
        let remove = ask(
            "Projeto não encontrado",
            format!("{} não existe mais. Remover da lista de recentes?", path.display()),
            vec![
                Choice::new("Manter", Tone::Neutral, false),
                Choice::new("Remover", Tone::Primary, true),
            ],
            cx,
        );
        if remove.await == Some(true) {
            this.update_in(cx, |this, window, cx| {
                this.update_recents(move |recents| recents.remove(&path), window, cx);
            })
            .ok();
        }
    }

    // Criar projeto

    fn show_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_project.is_none() {
            let home = self.dirs.home.clone();
            let view = cx.new(|cx| NewProjectView::new(home, window, cx));
            let subscription = cx.subscribe_in(&view, window, Self::on_new_project_event);
            self.new_project =
                Some(Open { view, _subscription: subscription, session_observer: None });
        }
        self.show(Screen::NewProject, window, cx);
        let Some(view) = self.new_project().cloned() else { return };
        view.update(cx, |view, cx| view.focus_name(window, cx));

        let (dotnet, home) = (self.dotnet.clone(), self.dirs.home.clone());
        let sdk = cx.background_spawn(async move { dotnet.sdk_version(&home) });
        cx.spawn(async move |_, cx| {
            let sdk = sdk.await.map_err(|error| SharedString::from(error.to_string()));
            view.update(cx, |view, cx| view.set_sdk(sdk, cx));
        })
        .detach();
    }

    fn on_new_project_event(
        &mut self,
        view: &Entity<NewProjectView>,
        event: &NewProjectEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            NewProjectEvent::Cancel => self.leave_new_project(window, cx),
            NewProjectEvent::Browse => self.pick_location(view.clone(), window, cx),
            NewProjectEvent::Create(project) => {
                self.create_project(view.clone(), project.clone(), window, cx);
            }
        }
    }

    fn leave_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_project = None;
        let screen = if self.editor.is_some() { Screen::Editor } else { Screen::Start };
        self.show(screen, window, cx);
    }

    fn pick_location(
        &mut self,
        view: Entity<NewProjectView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Escolher".into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            let picked = paths.await;
            cx.update(|window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        view.update(cx, |view, cx| view.set_location(path, window, cx));
                    }
                }
                Ok(Err(error)) => notify_error(format!("{error:#}"), window, cx),
                Ok(Ok(None)) | Err(_) => {}
            })
            .ok();
        })
        .detach();
    }

    fn create_project(
        &mut self,
        view: Entity<NewProjectView>,
        project: ProjectRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        view.update(cx, |view, cx| {
            view.set_status(CreateStatus::Running("Iniciando o dotnet...".into()), cx);
        });
        let dotnet = self.dotnet.clone();
        let (sender, lines) = async_channel::unbounded();
        let creation = cx.background_spawn(async move {
            project.create(&dotnet, &|line| {
                sender.try_send(line).ok();
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let mut log = Vec::new();
            while let Ok(line) = lines.recv().await {
                log.push(line.clone());
                view.update(cx, |view, cx| {
                    view.set_status(CreateStatus::Running(line.into()), cx);
                });
            }
            match creation.await {
                Ok(layout) => Self::open_created(this, layout, log, cx).await,
                Err(error) => view.update(cx, |view, cx| {
                    view.set_status(CreateStatus::Failed(error.to_string().into()), cx);
                }),
            }
        })
        .detach();
    }

    async fn open_created(
        this: WeakEntity<Self>,
        layout: Layout,
        log: Vec<String>,
        cx: &mut AsyncWindowContext,
    ) {
        let editor = Self::load_solution(this.clone(), layout.solution_file.clone(), cx).await;
        this.update_in(cx, |this, window, cx| {
            this.new_project = None;
            let message =
                format!("Projeto criado em {}", display_path(&layout.root, &this.dirs.home));
            let Some(editor) = editor else {
                // O projeto existe, mas o usuário preferiu ficar com o que estava aberto.
                window.push_notification(Notification::success(message), cx);
                this.refresh_recents(window, cx);
                return this.leave_new_project(window, cx);
            };
            editor.read(cx).output().clone().update(cx, |output, cx| {
                for line in log {
                    output.push(line, cx);
                }
                output.push(message, cx);
            });
            this.open_file(&editor, layout.project_dir.join("Program.cs"), None, window, cx);
        })
        .ok();
    }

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
            EditorEvent::OpenFile(path) => self.open_file(editor, path.clone(), None, window, cx),
            EditorEvent::OpenAt(path, position) => {
                self.open_file(editor, path.clone(), Some(*position), window, cx);
            }
            EditorEvent::Terminal(panel, event) => self.on_terminal_event(panel, event, window, cx),
            EditorEvent::SendRequest(panel, line) => self.send_request(panel, *line, window, cx),
            EditorEvent::Edited(panel) => self.on_document_edited(panel, window, cx),
            EditorEvent::Left(panel) => self.auto_save_now(vec![panel.clone()], window, cx),
            EditorEvent::ResolveSave(panel, choice) => {
                self.resolve_save_problem(panel, *choice, window, cx);
            }
            EditorEvent::Zoom(larger) => self.step_zoom(*larger, window, cx),
            EditorEvent::Git(event) => self.on_git_event(editor, event, window, cx),
            EditorEvent::Tests(event) => self.on_tests_event(editor, event, window, cx),
            EditorEvent::Log(line) => self.log(line.clone(), cx),
            EditorEvent::ApplyEdits(edits, before) => {
                self.apply_file_edits(edits.clone(), before, window, cx);
            }
            EditorEvent::Search(query) => self.search(editor, query.clone(), cx),
            EditorEvent::CloseRequested(panel) => self.close_document(panel.clone(), window, cx),
        }
    }

    fn load_dir(&mut self, editor: &Entity<EditorView>, path: PathBuf, cx: &mut Context<Self>) {
        let editor = editor.downgrade();
        let listing = cx.background_spawn({
            let path = path.clone();
            async move { list_dir(&path) }
        });
        cx.spawn(async move |_, cx| {
            let entries = listing.await.map_err(|error| SharedString::from(error.to_string()));
            editor.update(cx, |editor, cx| editor.set_dir(path, entries, cx)).ok();
        })
        .detach();
    }

    fn open_file(
        &mut self,
        editor: &Entity<EditorView>,
        path: PathBuf,
        position: Option<(u32, u32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = editor.downgrade();
        let opening = cx.background_spawn({
            let path = path.clone();
            async move { (Document::open(&path), EditorStyle::for_file(&path)) }
        });
        cx.spawn_in(window, async move |this, cx| {
            // Um arquivo já aberto só é trazido para a frente, com o texto que está em edição.
            let activate = |editor: &mut EditorView, window: &mut Window, cx: &mut Context<_>| {
                let Some(panel) = editor.find(&path, cx) else { return false };
                editor.activate(&panel, window, cx);
                if let Some(position) = position {
                    panel.update(cx, |panel, cx| panel.go_to(position, window, cx));
                }
                true
            };
            if editor.update_in(cx, activate).unwrap_or(true) {
                return;
            }
            let (opened, style) = opening.await;
            let added = editor.update_in(cx, |editor, window, cx| match opened {
                // Outro duplo clique pode ter aberto o mesmo arquivo durante a leitura.
                Ok(_) if activate(editor, window, cx) => None,
                Ok((document, text)) => {
                    let panel = editor.add_document(document, text, style, window, cx);
                    if let Some(position) = position {
                        panel.update(cx, |panel, cx| panel.go_to(position, window, cx));
                    }
                    Some(panel)
                }
                Err(error) => {
                    notify_error(error.to_string(), window, cx);
                    None
                }
            });
            if let Ok(Some(panel)) = added {
                this.update(cx, |this, cx| this.attach_language(&panel, cx)).ok();
            }
        })
        .detach();
    }

    fn search(&mut self, editor: &Entity<EditorView>, query: SearchQuery, cx: &mut Context<Self>) {
        self.search_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = cancel.clone();

        let (roots, unsaved) = editor.read_with(cx, |editor, cx| {
            (search::roots(editor.solution()), editor.unsaved_texts(cx))
        });
        let find = editor.read(cx).find_panel().downgrade();
        let is_cancelled = cancel.clone();
        let timer = cx.background_executor().timer(Duration::from_millis(150));
        cx.spawn(async move |_, cx| {
            // Espera a digitação assentar antes de varrer o disco.
            timer.await;
            if is_cancelled.load(Ordering::Relaxed) {
                return;
            }
            let searching = cx
                .background_spawn(async move { search::search(&roots, &query, &unsaved, &cancel) });
            let results = searching.await.map_err(|error| SharedString::from(error.to_string()));
            if !is_cancelled.load(Ordering::Relaxed) {
                find.update(cx, |find, cx| find.set_results(results, cx)).ok();
            }
        })
        .detach();
    }

    // Linguagem

    fn start_language(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        let solution = editor.read(cx).solution().clone();
        let language = cx.new(|cx| CSharp::new(solution, self.dotnet.clone(), &self.dirs, cx));
        let editor = editor.downgrade();
        let subscriptions = [
            cx.observe(&language, {
                let editor = editor.clone();
                move |_, language, cx| {
                    let text = match language.read(cx).status() {
                        LanguageStatus::Installing => "C#: instalando...".into(),
                        LanguageStatus::Loading => "C#: carregando...".into(),
                        LanguageStatus::Ready => "C# pronto".into(),
                        LanguageStatus::Failed(_) => SharedString::from("C# indisponível"),
                    };
                    editor.update(cx, |editor, cx| editor.set_language_status(text, cx)).ok();
                }
            }),
            cx.subscribe(&language, move |this, _, event: &LanguageEvent, cx| match event {
                LanguageEvent::Problems => this.update_problems(cx),
                LanguageEvent::Log(line) => this.log(line.clone(), cx),
                LanguageEvent::NeedsRestore(projects) => this.restore(projects.clone(), cx),
            }),
        ];
        self.language = Some((language, subscriptions));
    }

    fn attach_language(&mut self, panel: &Entity<DocumentPanel>, cx: &mut Context<Self>) {
        if let Some((language, _)) = &self.language {
            language.update(cx, |language, cx| language.attach(panel, cx));
        }
        if let Some(editor) = self.editor() {
            let debugger = editor.read(cx).debugger().clone();
            debugger.update(cx, |debugger, cx| debugger.attach(panel, cx));
        }
    }

    /// Escreve uma linha no painel "Saída".
    fn log(&mut self, line: impl Into<SharedString>, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor() {
            editor.read(cx).output().clone().update(cx, |output, cx| output.push(line, cx));
        }
    }

    /// Baixa os pacotes que faltam, para o servidor de C# entender as referências.
    fn restore(&mut self, projects: Vec<PathBuf>, cx: &mut Context<Self>) {
        let dotnet = self.dotnet.clone();
        let (sender, lines) = async_channel::unbounded();
        let restoring = cx.background_spawn(async move {
            for project in projects {
                let folder = project.parent().unwrap_or(&project).to_path_buf();
                let arguments = ["restore".into(), project.into_os_string()];
                let result = dotnet.run(&arguments, &folder, &|line| {
                    sender.try_send(line).ok();
                });
                if let Err(error) = result {
                    sender.try_send(error.to_string()).ok();
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Ok(line) = lines.recv().await {
                this.update(cx, |this, cx| this.log(line, cx)).ok();
            }
            restoring.await;
        })
        .detach();
    }

    /// O documento ativo e o serviço de C#, para um comando sobre o cursor.
    fn language_target(&self, cx: &App) -> Option<(Entity<CSharp>, Entity<DocumentPanel>)> {
        let panel = self.editor()?.read(cx).active()?.clone();
        Some((self.language.as_ref()?.0.clone(), panel))
    }

    fn rename_symbol(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((language, panel)) = self.language_target(cx) else { return };
        if window.has_active_dialog(cx) {
            return;
        }
        let current = panel.read(cx).word_at_cursor(cx);
        if current.is_empty() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let title = format!("Renomear {current}");
            let Some(name) = ask_text(title, "Renomear", current.clone(), cx).await else { return };
            if name.is_empty() || name == current {
                return;
            }
            let (request, before) = language.read_with(cx, |language, cx| {
                (language.rename(&panel, name, cx), language.open_texts(cx))
            });
            let Some(request) = request else { return };
            let result = request.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(edits) => this.apply_file_edits(edits, &before, window, cx),
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    fn find_references(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((language, panel)) = self.language_target(cx) else { return };
        let Some(editor) = self.editor().cloned() else { return };
        let Some(request) = language.read(cx).references(&panel, cx) else { return };
        let word = panel.read(cx).word_at_cursor(cx);
        cx.spawn_in(window, async move |_, cx| {
            let locations = match request.await {
                Ok(locations) => locations,
                Err(error) => {
                    cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
                    return;
                }
            };
            let unsaved = editor.read_with(cx, |editor, cx| editor.unsaved_texts(cx));
            let describing = cx.background_spawn(async move {
                let locations: Vec<_> = locations
                    .into_iter()
                    .filter_map(|location| {
                        let (start, end) = (location.range.start, location.range.end);
                        let range = (start.line, start.character)..(end.line, end.character);
                        Some((uri_to_path(location.uri.as_str())?, range))
                    })
                    .collect();
                edits::describe_locations(&locations, &unsaved)
            });
            let results = describing.await;
            editor
                .update_in(cx, |editor, window, cx| {
                    editor.show_locations(&format!("Referências a {word}"), results, window, cx);
                })
                .ok();
        })
        .detach();
    }

    fn format_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((language, panel)) = self.language_target(cx) else { return };
        let indent = panel.read(cx).indent(cx);
        let Some(request) = language.read(cx).format(&panel, indent, cx) else { return };
        let before = panel.read(cx).text(cx);
        cx.spawn_in(window, async move |_, cx| {
            let result = request.await;
            panel
                .update_in(cx, |panel, window, cx| match result {
                    // As posições valem para o texto enviado; se ele mudou, a resposta não serve.
                    Ok(edits) if panel.text(cx) == before => {
                        panel.apply_position_edits(&edits, window, cx);
                    }
                    Ok(_) => {}
                    Err(error) => notify_error(error.to_string(), window, cx),
                })
                .ok();
        })
        .detach();
    }

    /// Aplica trocas em vários arquivos: nos abertos, pelo editor; nos outros, direto no disco.
    /// Aplica trocas que valem para os textos em `before`. Se algum já é outro, não muda nada:
    /// as posições cairiam no lugar errado.
    fn apply_file_edits(
        &mut self,
        files: FileEdits,
        before: &OpenTexts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let is_stale = files.iter().any(|(path, _)| {
            let panel = editor.read(cx).find(path, cx);
            panel.is_some_and(|panel| before.get(path) != Some(&panel.read(cx).text(cx)))
        });
        if is_stale {
            return notify_error("O código mudou durante o pedido. Tente outra vez.", window, cx);
        }
        let mut closed = Vec::new();
        for (path, edits) in files {
            match editor.read(cx).find(&path, cx) {
                Some(panel) => {
                    panel.update(cx, |panel, cx| panel.apply_position_edits(&edits, window, cx));
                }
                None => closed.push((path, edits)),
            }
        }
        if closed.is_empty() {
            return;
        }
        let writing = cx.background_spawn(async move {
            let mut errors = Vec::new();
            for (path, changes) in closed {
                let result = Document::open_or_create(&path).and_then(|(mut document, text)| {
                    document.save(&edits::apply(&text, &changes), IfChanged::Fail)
                });
                errors.extend(result.err().map(|error| error.to_string()));
            }
            errors
        });
        cx.spawn_in(window, async move |_, cx| {
            let errors = writing.await;
            if !errors.is_empty() {
                cx.update(|window, cx| notify_error(errors.join("\n"), window, cx)).ok();
            }
        })
        .detach();
    }

    fn show_go_to_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let view = cx.new(|cx| GoToFileView::new(window, cx));
        let subscription = cx.subscribe_in(&view, window, Self::on_go_to_file_event);
        self.go_to_file =
            Some(Open { view: view.clone(), _subscription: subscription, session_observer: None });
        cx.notify();

        let solution = editor.read(cx).solution();
        let (roots, root) = (search::roots(solution), solution.root.clone());
        let listing = cx.background_spawn(async move {
            let entry = |path: PathBuf| FileEntry {
                label: path.strip_prefix(&root).unwrap_or(&path).display().to_string().into(),
                path,
            };
            let mut files: Vec<_> = search::list_files(&roots).into_iter().map(entry).collect();
            files.sort_by(|a, b| a.label.cmp(&b.label));
            files
        });
        cx.spawn(async move |_, cx| {
            let files = listing.await;
            view.update(cx, |view, cx| view.set_files(files, cx));
        })
        .detach();
    }

    fn on_go_to_file_event(
        &mut self,
        _: &Entity<GoToFileView>,
        event: &GoToFileEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_to_file = None;
        self.focus_handle.focus(window, cx);
        cx.notify();
        let Some(editor) = self.editor().cloned() else { return };
        let active = editor.read(cx).active().cloned();
        if let Some(active) = &active {
            active.update(cx, |active, cx| active.focus(window, cx));
        }
        match event {
            GoToFileEvent::Go(Some(path), line) => {
                let position = line.map(|line| (line - 1, 0));
                self.open_file(&editor, path.clone(), position, window, cx);
            }
            GoToFileEvent::Go(None, Some(line)) => {
                if let Some(active) = active {
                    active.update(cx, |active, cx| active.go_to((line - 1, 0), window, cx));
                }
            }
            GoToFileEvent::Go(None, None) | GoToFileEvent::Dismiss => {}
        }
    }

    fn session(&self, cx: &App) -> Option<(PathBuf, Session)> {
        let editor = self.editor()?.read(cx);
        let documents = editor
            .documents()
            .map(|panel| {
                let panel = panel.read(cx);
                let document = panel.document();
                let (line, column) = panel.cursor(cx);
                OpenDocument {
                    path: document.path().to_path_buf(),
                    cursor: (line - 1, column - 1),
                    unsaved: panel.is_dirty().then(|| UnsavedText {
                        text: panel.text(cx).into(),
                        disk_hash: document.disk_hash(),
                    }),
                }
            })
            .collect();
        let active = editor.active().map(|active| active.read(cx).document().path().to_path_buf());
        Some((
            editor.solution().path.clone(),
            Session {
                documents,
                active,
                run: editor.run_choice().clone(),
                breakpoints: editor.debugger().read(cx).breakpoints().to_vec(),
            },
        ))
    }

    /// Guarda as abas e o texto não salvo pouco depois de cada mudança, para sobreviver a uma
    /// queda do aplicativo ou da máquina.
    fn schedule_session_save(&mut self, cx: &mut Context<Self>) {
        // Não reinicia a espera: o cursor piscando também notifica, e ela nunca terminaria.
        if self.session_task.is_some() {
            return;
        }
        let timer = cx.background_executor().timer(Duration::from_secs(1));
        self.session_task = Some(cx.spawn(async move |this, cx| {
            timer.await;
            if let Ok(saving) = this.update(cx, Self::save_session) {
                saving.await;
            }
            this.update(cx, |this, _| this.session_task = None).ok();
        }));
    }

    fn save_session(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let Some((solution, session)) = self.session(cx) else { return Task::ready(()) };
        if session == self.last_session {
            return Task::ready(());
        }
        self.last_session = session.clone();
        let sessions = self.sessions.clone();
        cx.background_spawn(async move {
            // Falhar aqui não atrapalha o trabalho: só a restauração deixa de acontecer.
            if let Err(error) = sessions.save(&solution, &session) {
                eprintln!("Não foi possível guardar a sessão: {error}");
            }
        })
    }

    /// Encerra a sessão da solução aberta. O que o usuário não salvou aqui foi descartado por ele,
    /// então não pode voltar depois.
    ///
    /// Grava na própria thread da interface: é pouco, e a janela pode estar prestes a fechar.
    fn finish_session(&mut self, cx: &mut Context<Self>) {
        self.session_task = None;
        // Com a janela fechando, nada disto seria encerrado sozinho.
        self.stop_program(cx);
        self.run = RunState::default();
        self.git = GitState::default();
        if self.editor.as_ref().is_none_or(|open| open.session_observer.is_none()) {
            // As abas ainda estavam voltando: gravar agora apagaria as que faltam.
            return;
        }
        let Some((solution, mut session)) = self.session(cx) else { return };
        for document in &mut session.documents {
            document.unsaved = None;
        }
        if let Err(error) = self.sessions.save(&solution, &session) {
            eprintln!("Não foi possível guardar a sessão: {error}");
        }
    }

    /// Reabre as abas da última vez em que a solução foi usada. Devolve `false` se a sessão existe
    /// mas não pôde ser lida.
    async fn restore_session(
        this: &WeakEntity<Self>,
        editor: &Entity<EditorView>,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let solution = editor.read_with(cx, |editor, _| editor.solution().path.clone());
        let Ok(sessions) = this.read_with(cx, |this, _| this.sessions.clone()) else {
            return false;
        };
        let loading = cx.background_spawn(async move {
            let loaded = sessions.load(&solution);
            let problem = loaded.as_ref().err().map(ToString::to_string);
            let session = loaded.unwrap_or_default();
            let mut recovered = Vec::new();
            let documents: Vec<_> = session
                .documents
                .into_iter()
                .filter_map(|open| {
                    match Document::open(&open.path) {
                        Ok((document, text)) => Some((open, document, text)),
                        // Um arquivo apagado não volta, mas o texto não salvo não pode sumir.
                        Err(_) => {
                            recovered.extend(sessions.recover(&open));
                            None
                        }
                    }
                })
                .map(|(open, document, text)| {
                    let style = EditorStyle::for_file(&open.path);
                    (open, document, text, style)
                })
                .collect();
            (documents, session.active, session.run, session.breakpoints, recovered, problem)
        });
        let (documents, active, run, breakpoints, recovered, problem) = loading.await;
        cx.update(|window, cx| {
            for file in recovered {
                let message = format!(
                    "Um arquivo com alterações não salvas não existe mais. O texto está em {}",
                    file.display()
                );
                notify_error(message, window, cx);
            }
            if let Some(problem) = &problem {
                let message = format!("Não foi possível ler as abas da última vez: {problem}");
                notify_error(message, window, cx);
            }
        })
        .ok();
        let debugger = editor.read_with(cx, |editor, _| editor.debugger().clone());
        debugger.update(cx, |debugger, cx| debugger.set_breakpoints(breakpoints, cx));
        this.update(cx, |this, cx| this.load_run_options(editor, run, cx)).ok();
        editor
            .update_in(cx, |editor, window, cx| {
                for (open, mut document, text, style) in documents {
                    if let Some(unsaved) = &open.unsaved {
                        document.set_disk_hash(unsaved.disk_hash);
                    }
                    let panel = editor.add_document(document, text, style, window, cx);
                    panel.update(cx, |panel, cx| {
                        if let Some(unsaved) = open.unsaved {
                            panel.restore_unsaved(unsaved.text, window, cx);
                        }
                        panel.go_to(open.cursor, window, cx);
                    });
                }
                if let Some(panel) = active.and_then(|path| editor.find(&path, cx)) {
                    editor.activate(&panel, window, cx);
                }
            })
            .ok();
        let panels: Vec<_> =
            editor.read_with(cx, |editor, _| editor.documents().cloned().collect());
        this.update(cx, |this, cx| {
            for panel in panels {
                this.attach_language(&panel, cx);
            }
        })
        .ok();
        problem.is_none()
    }

    /// Grava o documento. Devolve `false` se ele continua com alterações pendentes.
    async fn save_document(
        this: &WeakEntity<Self>,
        panel: &Entity<DocumentPanel>,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let mut if_changed = IfChanged::Fail;
        loop {
            let result = Self::write_document(this, panel, if_changed, true, cx).await;
            match result {
                Ok(()) => return true,
                Err(DocumentError::ChangedOnDisk(path)) => {
                    match Self::ask_conflict(&path, cx).await {
                        Some(Conflict::Overwrite) => if_changed = IfChanged::Overwrite,
                        Some(Conflict::Reload) => return Self::reload(panel, path, cx).await,
                        None => return false,
                    }
                }
                Err(error) => {
                    cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
                    return false;
                }
            }
        }
    }

    /// Grava o documento como está. `apply_style` aplica antes as regras do `.editorconfig`.
    async fn write_document(
        this: &WeakEntity<Self>,
        panel: &Entity<DocumentPanel>,
        if_changed: IfChanged,
        apply_style: bool,
        cx: &mut AsyncWindowContext,
    ) -> Result<(), DocumentError> {
        // Sem a janela, não há mais o que gravar.
        let Ok(lock) = this.read_with(cx, |this, _| this.save_lock.clone()) else { return Ok(()) };
        {
            let _guard = lock.lock().await;
            if apply_style {
                let path = panel.read_with(cx, |panel, _| panel.document().path().to_path_buf());
                let style = cx.background_spawn(async move { EditorStyle::for_file(&path) }).await;
                cx.update(|window, cx| {
                    panel.update(cx, |panel, cx| panel.apply_style(&style, window, cx));
                })
                .ok();
            }
            let (mut document, text) =
                panel.read_with(cx, |panel, cx| (panel.document().clone(), panel.text(cx)));
            let (result, document, text) = cx
                .background_spawn(async move {
                    let result = document.save(&text, if_changed);
                    (result, document, text)
                })
                .await;
            result?;
            panel.update(cx, |panel, cx| panel.mark_saved(document, text, cx));
        }
        this.update(cx, |this, cx| this.refresh(cx)).ok();
        Ok(())
    }

    async fn ask_conflict(path: &Path, cx: &mut AsyncWindowContext) -> Option<Conflict> {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        ask(
            "O arquivo mudou no disco",
            format!(
                "Outro programa alterou {name} depois que você o abriu. Sobrescrever apaga a \
                 alteração dele; recarregar descarta a sua."
            ),
            vec![
                Choice::new("Cancelar", Tone::Neutral, None),
                Choice::new("Recarregar", Tone::Neutral, Some(Conflict::Reload)),
                Choice::new("Sobrescrever", Tone::Danger, Some(Conflict::Overwrite)),
            ],
            cx,
        )
        .await
        .flatten()
    }

    async fn reload(
        panel: &Entity<DocumentPanel>,
        path: PathBuf,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let opened = cx.background_spawn(async move { Document::open(&path) }).await;
        cx.update(|window, cx| match opened {
            Ok((document, text)) => {
                panel.update(cx, |panel, cx| panel.replace(document, text, window, cx));
                true
            }
            Err(error) => {
                notify_error(error.to_string(), window, cx);
                false
            }
        })
        .unwrap_or(false)
    }

    fn save_all(
        &mut self,
        panels: Vec<Entity<DocumentPanel>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            for panel in panels {
                Self::save_document(&this, &panel, cx).await;
            }
        })
        .detach();
    }

    fn dirty(&self, cx: &App) -> Vec<Entity<DocumentPanel>> {
        self.editor().map(|editor| editor.read(cx).dirty(cx)).unwrap_or_default()
    }

    /// Pergunta sobre as alterações não salvas. `true` se for seguro fechar tudo.
    async fn confirm_unsaved(this: &WeakEntity<Self>, cx: &mut AsyncWindowContext) -> bool {
        Self::wait_for_saves(this, cx).await;
        match this.read_with(cx, |this, cx| this.dirty(cx)) {
            Ok(dirty) => Self::confirm_discard(this, dirty, cx).await,
            Err(_) => true,
        }
    }

    /// Espera a gravação em andamento. Antes dela terminar, não dá para saber o que falta salvar.
    async fn wait_for_saves(this: &WeakEntity<Self>, cx: &mut AsyncWindowContext) {
        if let Ok(lock) = this.read_with(cx, |this, _| this.save_lock.clone()) {
            lock.lock().await;
        }
    }

    async fn confirm_discard(
        this: &WeakEntity<Self>,
        dirty: Vec<Entity<DocumentPanel>>,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        Self::auto_save_before_closing(this, &dirty, cx).await;
        let mut dirty = dirty;
        dirty.retain(|panel| panel.read_with(cx, |panel, _| panel.is_dirty()));
        let message = match &dirty[..] {
            [] => return true,
            [panel] => {
                let name = panel.read_with(cx, |panel, _| panel.name());
                format!("{name} tem alterações que ainda não foram salvas.")
            }
            many => format!("{} arquivos têm alterações que ainda não foram salvas.", many.len()),
        };
        let answer = ask(
            "Salvar as alterações?",
            message,
            vec![
                Choice::new("Cancelar", Tone::Neutral, None),
                Choice::new("Não salvar", Tone::Danger, Some(Unsaved::Discard)),
                Choice::new("Salvar", Tone::Primary, Some(Unsaved::Save)),
            ],
            cx,
        );
        match answer.await.flatten() {
            None => false,
            Some(Unsaved::Discard) => true,
            Some(Unsaved::Save) => {
                for panel in &dirty {
                    if !Self::save_document(this, panel, cx).await {
                        return false;
                    }
                }
                true
            }
        }
    }

    fn close_document(
        &mut self,
        panel: Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            Self::wait_for_saves(&this, cx).await;
            let dirty = panel.read_with(cx, |panel, _| panel.is_dirty());
            let dirty = if dirty { vec![panel.clone()] } else { Vec::new() };
            if Self::confirm_discard(&this, dirty, cx).await {
                this.update_in(cx, |this, window, cx| {
                    if let Some(editor) = this.editor().cloned() {
                        editor.update(cx, |editor, cx| editor.remove_document(&panel, window, cx));
                        if editor.read(cx).documents().next().is_none() {
                            this.focus_handle.focus(window, cx);
                        }
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn close_solution(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_none() || window.has_active_dialog(cx) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            if Self::confirm_unsaved(&this, cx).await {
                this.update_in(cx, |this, window, cx| {
                    this.finish_session(cx);
                    this.editor = None;
                    this.language = None;
                    this.refresh_recents(window, cx);
                    this.show(Screen::Start, window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// Decide se a janela pode fechar agora. Se houver o que salvar, pergunta e fecha depois.
    fn allow_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_saving = self.save_lock.try_lock().is_none();
        if !is_saving && self.dirty(cx).is_empty() {
            self.finish_session(cx);
            return true;
        }
        if !window.has_active_dialog(cx) {
            cx.spawn_in(window, async move |this, cx| {
                if Self::confirm_unsaved(&this, cx).await {
                    this.update(cx, |this, cx| this.finish_session(cx)).ok();
                    cx.update(|window, _| window.remove_window()).ok();
                }
            })
            .detach();
        }
        false
    }

    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.allow_close(window, cx) {
            window.remove_window();
        }
    }

    // Aparência

    fn set_theme(&mut self, choice: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.change_settings(|settings| settings.theme = choice, window, cx);
    }

    /// Muda as preferências, mostra o efeito e grava.
    fn change_settings(
        &mut self,
        change: impl FnOnce(&mut Settings),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.settings.clone();
        change(&mut self.settings);
        if self.settings == before {
            return;
        }
        theme::apply(&self.settings, window, cx);
        if let Some(editor) = self.editor().cloned() {
            let settings = self.settings.clone();
            let ratio = f32::from(settings.app_scale) / f32::from(before.app_scale.max(1));
            editor.update(cx, |editor, cx| {
                editor.set_settings(settings, cx);
                editor.scale_docks(ratio, window, cx);
            });
        }
        let (saved, file) = (self.saved_settings.clone(), self.dirs.settings_file());
        cx.spawn_in(window, async move |this, cx| {
            // Uma gravação por vez, sempre com o valor mais novo: as da roda do mouse se juntam.
            let mut saved = saved.lock().await;
            let Ok(settings) = this.read_with(cx, |this, _| this.settings.clone()) else { return };
            if *saved == settings {
                return;
            }
            saved.clone_from(&settings);
            let saving = cx.background_spawn(async move { settings.save(&file) });
            if let Err(error) = saving.await {
                let message = format!("Não foi possível guardar as preferências: {error}");
                cx.update(|window, cx| notify_error(message, window, cx)).ok();
            }
        })
        .detach();
    }

    /// Próximo tamanho da lista, para cima ou para baixo.
    fn step_scale(&mut self, larger: bool, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.settings.app_scale;
        let mut scales = APP_SCALES.into_iter();
        let next = match larger {
            true => scales.find(|scale| *scale > current),
            false => scales.rfind(|scale| *scale < current),
        };
        if let Some(next) = next {
            self.change_settings(|settings| settings.app_scale = next, window, cx);
        }
    }

    fn step_zoom(&mut self, larger: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (smallest, largest) = EDITOR_ZOOM_RANGE;
        let current = self.settings.editor_zoom;
        let next = if larger { current + 10 } else { current.saturating_sub(10) };
        let next = next.clamp(smallest, largest);
        self.change_settings(|settings| settings.editor_zoom = next, window, cx);
    }

    fn menu_state(&self, cx: &App) -> MenuState {
        MenuState {
            has_editor: self.screen == Screen::Editor,
            settings: self.settings.clone(),
            runs_outside: self.editor().is_some_and(|editor| editor.read(cx).run_choice().outside),
        }
    }

    /// Troca o terminal do sistema, para os testes.
    pub fn set_system_terminal(&mut self, terminal: SystemTerminal) {
        self.system_terminal = Some(terminal);
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_dark = cx.theme().is_dark();
        let (icon, label, next) = match is_dark {
            true => (AppIcon::Sun, "Mudar para o tema claro", ThemeChoice::Light),
            false => (AppIcon::Moon, "Mudar para o tema escuro", ThemeChoice::Dark),
        };
        let solution = self
            .editor()
            .filter(|_| self.screen == Screen::Editor)
            .map(|editor| SharedString::from(editor.read(cx).solution().name.clone()));
        TitleBar::new()
            .on_close_window(cx.listener(|this, _, window, cx| this.request_close(window, cx)))
            .child(h_flex().gap_2().child(logo(18., cx)).child(self.menu_bar.clone()).when_some(
                solution,
                |bar, name| {
                    bar.child(
                        div()
                            .flex_none()
                            .max_w(ui(280.))
                            .truncate()
                            .px_2()
                            .rounded(cx.theme().radius)
                            .bg(cx.theme().muted)
                            .text_sm()
                            .font_semibold()
                            .child(name),
                    )
                },
            ))
            .child(
                h_flex()
                    .px_2()
                    // Sem isto, o clique nos botões começa a arrastar a janela.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new("toggle-theme")
                            .ghost()
                            .small()
                            .icon(Icon::new(icon))
                            .tooltip(label)
                            .accessibility_label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_theme(next, window, cx);
                            })),
                    ),
            )
    }

    fn toggle_dock(&self, placement: DockPlacement, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| editor.toggle_dock(placement, window, cx));
        }
    }
}

fn notify_error(message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(message).autohide(false), cx);
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.screen {
            Screen::Start => self.start.clone().into_any_element(),
            Screen::NewProject => {
                div().size_full().children(self.new_project().cloned()).into_any_element()
            }
            Screen::Editor => div().size_full().children(self.editor().cloned()).into_any_element(),
        };
        v_flex()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(ui(13.))
            .on_action(cx.listener(|this, _: &NewProject, window, cx| {
                this.show_new_project(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenProject, window, cx| {
                this.pick_and_open(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFolder, window, cx| {
                this.pick_and_open(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.request_close(window, cx)))
            .on_action(cx.listener(|this, _: &UseSystemTheme, window, cx| {
                this.set_theme(ThemeChoice::System, window, cx);
            }))
            .on_action(cx.listener(|this, _: &UseLightTheme, window, cx| {
                this.set_theme(ThemeChoice::Light, window, cx);
            }))
            .on_action(cx.listener(|this, _: &UseDarkTheme, window, cx| {
                this.set_theme(ThemeChoice::Dark, window, cx);
            }))
            .on_action(cx.listener(|this, action: &SetAppScale, window, cx| {
                this.change_settings(|settings| settings.app_scale = action.0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &IncreaseScale, window, cx| {
                this.step_scale(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DecreaseScale, window, cx| {
                this.step_scale(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetScale, window, cx| {
                this.change_settings(|settings| settings.app_scale = 100, window, cx);
            }))
            .on_action(cx.listener(|this, action: &SetEditorZoom, window, cx| {
                this.change_settings(|settings| settings.editor_zoom = action.0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomEditorIn, window, cx| {
                this.step_zoom(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomEditorOut, window, cx| {
                this.step_zoom(false, window, cx);
            }))
            .on_action(cx.listener(|this, action: &SetAutoSave, window, cx| {
                this.set_auto_save(action.0, window, cx);
            }))
            .when(self.screen == Screen::Editor, |root| {
                root.on_action(cx.listener(|this, action: &RunOutside, _, cx| {
                    if let Some(editor) = this.editor().cloned() {
                        editor.update(cx, |editor, cx| editor.set_outside(action.0, cx));
                    }
                }))
                .on_action(cx.listener(|this, _: &Save, window, cx| {
                    let active = this.editor().and_then(|editor| editor.read(cx).active().cloned());
                    // Com o salvamento automático, o Ctrl+S ainda aplica o `.editorconfig`.
                    let is_automatic = this.settings.auto_save != AutoSave::Off;
                    let dirty = active.filter(|a| is_automatic || a.read(cx).is_dirty());
                    this.save_all(dirty.into_iter().collect(), window, cx);
                }))
                .on_action(cx.listener(|this, _: &SaveAll, window, cx| {
                    this.save_all(this.dirty(cx), window, cx);
                }))
                .on_action(cx.listener(|this, _: &CloseDocument, window, cx| {
                    let active = this.editor().and_then(|editor| editor.read(cx).active().cloned());
                    if let Some(active) = active {
                        this.close_document(active, window, cx);
                    }
                }))
                .on_action(cx.listener(|this, _: &CloseSolution, window, cx| {
                    this.close_solution(window, cx);
                }))
                .on_action(cx.listener(|this, _: &FindInFiles, window, cx| {
                    if let Some(editor) = this.editor().cloned() {
                        editor.update(cx, |editor, cx| editor.show_find(window, cx));
                    }
                }))
                .on_action(cx.listener(|this, _: &ShowProblems, window, cx| {
                    if let Some(editor) = this.editor().cloned() {
                        editor.update(cx, |editor, cx| editor.show_problems(window, cx));
                    }
                }))
                .on_action(cx.listener(|this, _: &Build, window, cx| {
                    this.build_solution(BuildKind::Build, window, cx);
                }))
                .on_action(cx.listener(|this, _: &Rebuild, window, cx| {
                    this.build_solution(BuildKind::Rebuild, window, cx);
                }))
                .on_action(cx.listener(|this, _: &Clean, window, cx| {
                    this.build_solution(BuildKind::Clean, window, cx);
                }))
                .on_action(
                    cx.listener(|this, _: &Run, window, cx| this.start_program(false, window, cx)),
                )
                .on_action(cx.listener(|this, _: &Stop, _, cx| this.stop_program(cx)))
                .on_action(cx.listener(|this, _: &Debug, window, cx| this.debug(window, cx)))
                .on_action(cx.listener(|this, _: &Watch, window, cx| {
                    this.start_program(true, window, cx);
                }))
                .on_action(cx.listener(|this, _: &SendRequest, window, cx| {
                    this.send_request_at_cursor(window, cx);
                }))
                .on_action(cx.listener(|this, _: &Pause, _, cx| this.pause(cx)))
                .on_action(cx.listener(|this, _: &RunTests, window, cx| {
                    this.run_all_tests(window, cx);
                }))
                .on_action(cx.listener(|this, _: &ShowGit, window, cx| {
                    if let Some(editor) = this.editor().cloned() {
                        editor.update(cx, |editor, cx| editor.show_git(window, cx));
                    }
                }))
                .on_action(cx.listener(|this, _: &ShowHistory, window, cx| {
                    if let Some(editor) = this.editor().cloned() {
                        editor.update(cx, |editor, cx| editor.show_history(window, cx));
                    }
                }))
                .on_action(cx.listener(|this, _: &ShowTests, window, cx| {
                    if let Some(editor) = this.editor().cloned() {
                        editor.update(cx, |editor, cx| editor.show_tests(window, cx));
                    }
                }))
                .on_action(cx.listener(|this, _: &StepOver, _, cx| this.step("next", cx)))
                .on_action(cx.listener(|this, _: &StepInto, _, cx| this.step("stepIn", cx)))
                .on_action(cx.listener(|this, _: &StepOut, _, cx| this.step("stepOut", cx)))
                .on_action(cx.listener(|this, _: &ToggleBreakpoint, _, cx| {
                    this.toggle_breakpoint(cx);
                }))
                .on_action(cx.listener(|this, _: &EditCondition, window, cx| {
                    this.edit_condition(window, cx);
                }))
                .on_action(cx.listener(|this, _: &NewTerminal, window, cx| {
                    this.open_shell(window, cx);
                }))
                .on_action(cx.listener(|this, _: &ManagePackages, window, cx| {
                    this.show_packages(window, cx);
                }))
                .on_action(cx.listener(|this, _: &RenameSymbol, window, cx| {
                    this.rename_symbol(window, cx);
                }))
                .on_action(cx.listener(|this, _: &FindReferences, window, cx| {
                    this.find_references(window, cx);
                }))
                .on_action(cx.listener(|this, _: &FormatDocument, window, cx| {
                    this.format_document(window, cx);
                }))
                .on_action(cx.listener(|this, _: &GoToFile, window, cx| {
                    this.show_go_to_file(window, cx);
                }))
                .on_action(cx.listener(|this, _: &ToggleExplorer, window, cx| {
                    this.toggle_dock(DockPlacement::Right, window, cx);
                }))
                .on_action(cx.listener(|this, _: &ToggleOutput, window, cx| {
                    this.toggle_dock(DockPlacement::Bottom, window, cx);
                }))
            })
            .child(self.render_title_bar(cx))
            .child(div().flex_1().min_h_0().child(content))
            .children(self.go_to_file.as_ref().map(|open| open.view.clone()))
    }
}
