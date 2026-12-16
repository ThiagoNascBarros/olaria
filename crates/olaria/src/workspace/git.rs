//! Liga os painéis do Git ao repositório.

use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Entity, Task, WeakEntity, Window,
    component::WindowExt as _,
};
use olaria_core::{
    dotnet::Dotnet,
    editing::document::Document,
    vcs::git::{Branch, Change, ChangeKind, Commit, GitError, Repository, Status},
};

use super::{Workspace, notify_error};
use crate::{
    dialogs::{Choice, Tone, ask, ask_text},
    views::editor::{DiffSource, EditorView, GitEvent},
};

const HISTORY: usize = 500;

#[derive(Default)]
pub(super) struct GitState {
    repository: Option<Repository>,
    refreshing: Option<Task<()>>,
    /// Outra atualização foi pedida durante a atual.
    again: bool,
    /// Diferenças sendo carregadas.
    showing: Option<Task<()>>,
    /// Comando do usuário em andamento.
    running: Option<Task<()>>,
    /// Atualização de tempos em tempos, para o que muda fora da Olaria.
    _timer: Option<Task<()>>,
}

/// Tudo que os painéis mostram.
#[derive(Default)]
struct Snapshot {
    repository: Option<Repository>,
    status: Option<Status>,
    branches: Vec<Branch>,
    commits: Vec<Commit>,
    diff: Option<(DiffSource, String)>,
}

impl Snapshot {
    fn load(folder: &std::path::Path, diff: Option<DiffSource>) -> Result<Self, GitError> {
        let Some(repository) = Repository::find(folder)? else { return Ok(Self::default()) };
        let status = repository.status()?;
        let branches = repository.branches()?;
        let commits = if status.has_commits { repository.log(HISTORY)? } else { Vec::new() };
        // A alteração pode ter sumido da lista; aí a aba fica com o que já mostrava.
        let diff = diff.filter(|source| is_current(source, &status));
        let diff =
            diff.and_then(|source| Some((source.clone(), load_diff(&repository, &source).ok()?)));
        Ok(Self { repository: Some(repository), status: Some(status), branches, commits, diff })
    }
}

fn is_current(source: &DiffSource, status: &Status) -> bool {
    match source {
        DiffSource::Change(change, true) => status.staged.contains(change),
        DiffSource::Change(change, false) => {
            status.changes.contains(change) || status.conflicts.contains(change)
        }
        DiffSource::Commit(_) | DiffSource::Disk(_) => false,
    }
}

fn load_diff(repository: &Repository, source: &DiffSource) -> Result<String, GitError> {
    match source {
        DiffSource::Change(change, _) if change.kind == ChangeKind::Conflicted => {
            repository.read_conflict(&change.path)
        }
        DiffSource::Change(change, staged) => repository.diff(change, *staged),
        DiffSource::Commit(commit) => repository.commit_diff(&commit.hash),
        // Quem compara é o salvamento automático; nada no painel do Git leva até aqui.
        DiffSource::Disk(_) => Ok(String::new()),
    }
}

impl Workspace {
    /// Começa a acompanhar o repositório da solução aberta.
    pub(super) fn start_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let timer = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let refreshed = this.update_in(cx, |this, window, cx| {
                    if window.is_window_active() {
                        this.refresh_git(cx);
                    }
                });
                if refreshed.is_err() {
                    return;
                }
            }
        });
        self.git = GitState { _timer: Some(timer), ..GitState::default() };
        self.refresh_git(cx);
    }

    pub(super) fn refresh_git(&mut self, cx: &mut Context<Self>) {
        if self.git.refreshing.is_some() {
            self.git.again = true;
            return;
        }
        let Some(editor) = self.editor().cloned() else { return };
        self.git.refreshing = Some(cx.spawn(async move |this, cx| {
            loop {
                let (folder, diff) = editor.read_with(cx, |editor, cx| {
                    let diff = editor.diff().map(|diff| diff.read(cx).source().clone());
                    (editor.solution().root.clone(), diff)
                });
                let loading = cx.background_spawn(async move { Snapshot::load(&folder, diff) });
                let loaded = loading.await;
                let again = this.update(cx, |this, cx| {
                    let problem = loaded.as_ref().err().map(|error| error.to_string().into());
                    let git = editor.read(cx).git().clone();
                    git.update(cx, |git, cx| git.set_problem(problem, cx));
                    if let Ok(snapshot) = loaded {
                        this.git.repository = snapshot.repository;
                        editor.update(cx, |editor, cx| {
                            editor.set_git(
                                snapshot.status,
                                snapshot.branches,
                                snapshot.commits,
                                cx,
                            );
                            if let Some((source, text)) = snapshot.diff {
                                editor.update_diff(source, text, cx);
                            }
                        });
                    }
                    let again = std::mem::take(&mut this.git.again);
                    if !again {
                        this.git.refreshing = None;
                    }
                    again
                });
                if !again.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    pub(super) fn on_git_event(
        &mut self,
        editor: &Entity<EditorView>,
        event: &GitEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            GitEvent::Create => self.create_repository(window, cx),
            GitEvent::Stage(paths) => {
                self.run_git("Preparando...", false, window, cx, move |git| git.stage(&paths));
            }
            GitEvent::Unstage(paths) => {
                let status = editor.read(cx).git().read(cx).status();
                let has_commits = status.is_some_and(|status| status.has_commits);
                self.run_git("Retirando...", false, window, cx, move |git| {
                    git.unstage(&paths, has_commits)
                });
            }
            GitEvent::Discard(changes) => self.discard(changes, window, cx),
            GitEvent::Commit(message) => self.commit(editor, message, window, cx),
            GitEvent::Switch(name) => {
                self.run_git("Trocando de branch...", true, window, cx, move |git| {
                    git.switch(&name)
                });
            }
            GitEvent::CreateBranch => {
                cx.spawn_in(window, async move |this, cx| {
                    let Some(name) = ask_text("Nova branch", "Criar", "", cx).await else { return };
                    if name.is_empty() {
                        return;
                    }
                    this.update_in(cx, |this, window, cx| {
                        this.run_git("Criando a branch...", false, window, cx, move |git| {
                            git.create_branch(&name)
                        });
                    })
                    .ok();
                })
                .detach();
            }
            GitEvent::Fetch => self.run_git("Buscando...", false, window, cx, Repository::fetch),
            GitEvent::Pull => self.run_git("Recebendo...", true, window, cx, Repository::pull),
            GitEvent::Push => {
                let status = editor.read(cx).git().read(cx).status();
                let has_upstream = status.is_some_and(|status| status.upstream.is_some());
                self.run_git("Enviando...", false, window, cx, move |git| git.push(has_upstream));
            }
            GitEvent::ShowDiff(source) => self.show_diff(editor, source, window, cx),
            GitEvent::Open(path) => {
                if let Some(repository) = &self.git.repository {
                    let path = repository.root().join(path);
                    self.open_file(editor, path, None, window, cx);
                }
            }
            GitEvent::Resolve { path, original, resolved } => {
                self.run_git("Salvando...", false, window, cx, move |git| {
                    git.resolve(&path, &original, &resolved)
                });
            }
            GitEvent::CloseDiff => editor.update(cx, |editor, cx| editor.close_diff(window, cx)),
        }
    }

    /// Roda um comando e atualiza os painéis e as abas. Um por vez.
    ///
    /// `save` grava antes as alterações das abas, para comandos que mexem nos arquivos.
    fn run_git(
        &mut self,
        busy: &'static str,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        operation: impl FnOnce(&Repository) -> Result<(), GitError> + Send + 'static,
    ) {
        let Some(repository) = self.git.repository.clone() else { return };
        self.run_git_task(busy, save, window, cx, move || operation(&repository));
    }

    fn run_git_task(
        &mut self,
        busy: &'static str,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        operation: impl FnOnce() -> Result<(), GitError> + Send + 'static,
    ) {
        if self.git.running.is_some() {
            return;
        }
        let Some(editor) = self.editor().cloned() else { return };
        let git = editor.read(cx).git().clone();
        git.update(cx, |git, cx| git.set_busy(Some(busy), cx));
        let dirty = if save { self.dirty(cx) } else { Vec::new() };
        // O campo continua editável durante o commit; só a mensagem usada pode ser apagada.
        let used = (busy == COMMITTING).then(|| git.read(cx).message(cx));
        self.git.running = Some(cx.spawn_in(window, async move |this, cx| {
            let mut saved = true;
            for panel in dirty {
                saved = saved && Self::save_document(&this, &panel, cx).await;
            }
            let result = match saved {
                true => cx.background_spawn(async move { operation() }).await,
                false => Ok(()),
            };
            Self::reload_changed(&this, cx).await;
            this.update_in(cx, |this, window, cx| {
                this.git.running = None;
                git.update(cx, |git, cx| {
                    git.set_busy(None, cx);
                    if saved && result.is_ok() && used.is_some_and(|used| used == git.message(cx)) {
                        git.clear_message(window, cx);
                    }
                });
                if let Err(error) = result {
                    this.log(format!("Git: {error}"), cx);
                    notify_error(error.to_string(), window, cx);
                }
                this.refresh_git(cx);
                this.discover_tests(cx);
            })
            .ok();
        }));
    }

    fn commit(
        &mut self,
        editor: &Entity<EditorView>,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(status) = editor.read(cx).git().read(cx).status().cloned() else { return };
        self.run_git(COMMITTING, true, window, cx, move |git| {
            if status.staged.is_empty() {
                // Salvar as abas agora há pouco pode ter criado alterações novas.
                let changes = git.status()?.changes;
                let paths: Vec<_> = changes.into_iter().map(|change| change.path).collect();
                git.stage(&paths)?;
            }
            git.commit(&message)
        });
    }

    fn create_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let root = editor.read(cx).solution().root.clone();
        let dotnet: Dotnet = self.dotnet.clone();
        self.run_git_task("Criando...", false, window, cx, move || {
            Repository::create(&root)?;
            if !root.join(".gitignore").exists() {
                // Sem ele, `bin` e `obj` entrariam no primeiro commit. Se falhar, o repositório
                // continua válido e o usuário vê as pastas na lista.
                dotnet.capture(&["new", "gitignore"], &root).ok();
            }
            Ok(())
        });
    }

    fn discard(&mut self, changes: Vec<Change>, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(first) = changes.first() else { return };
        let name = first.path.display().to_string();
        let message = match first.kind {
            ChangeKind::Untracked => {
                format!("{name} é um arquivo novo e será excluído. Isso não pode ser desfeito.")
            }
            _ => format!("As alterações em {name} serão perdidas. Isso não pode ser desfeito."),
        };
        cx.spawn_in(window, async move |this, cx| {
            let choices = vec![
                Choice::new("Cancelar", Tone::Neutral, false),
                Choice::new("Descartar", Tone::Danger, true),
            ];
            if ask("Descartar as alterações?", message, choices, cx).await != Some(true) {
                return;
            }
            this.update_in(cx, |this, window, cx| {
                this.run_git("Descartando...", false, window, cx, move |git| {
                    changes.iter().try_for_each(|change| git.discard(change))
                });
            })
            .ok();
        })
        .detach();
    }

    fn show_diff(
        &mut self,
        editor: &Entity<EditorView>,
        source: DiffSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.git.repository.clone() else { return };
        let editor = editor.downgrade();
        let wanted = source.clone();
        let loading = cx.background_spawn(async move { load_diff(&repository, &wanted) });
        // Trocar a tarefa descarta o pedido anterior, que poderia chegar depois deste.
        self.git.showing = Some(cx.spawn_in(window, async move |_, cx| {
            let loaded = loading.await;
            cx.update(|window, cx| match loaded {
                Ok(text) => {
                    editor.update(cx, |editor, cx| editor.show_diff(source, text, window, cx)).ok();
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        }));
    }

    /// Mostra o que mudou no disco nas abas sem alterações por salvar.
    pub(super) async fn reload_changed(this: &WeakEntity<Self>, cx: &mut AsyncWindowContext) {
        let panels = this.read_with(cx, |this, cx| {
            let editor = this.editor().map(|editor| editor.read(cx));
            let panels = editor.into_iter().flat_map(|editor| editor.documents().cloned());
            panels.collect::<Vec<_>>()
        });
        for panel in panels.unwrap_or_default() {
            let (path, hash): (PathBuf, u64) = panel.read_with(cx, |panel, _| {
                (panel.document().path().to_path_buf(), panel.document().disk_hash())
            });
            let opened = cx.background_spawn(async move { Document::open(&path) }).await;
            // Um arquivo apagado continua na aba, que é a única cópia que restou.
            let Ok((document, text)) = opened else { continue };
            if document.disk_hash() == hash {
                continue;
            }
            cx.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    if !panel.is_dirty() && panel.document().disk_hash() == hash {
                        let (line, column) = panel.cursor(cx);
                        panel.replace(document, text, window, cx);
                        panel.go_to((line - 1, column - 1), window, cx);
                    }
                });
            })
            .ok();
        }
    }
}

const COMMITTING: &str = "Confirmando...";
