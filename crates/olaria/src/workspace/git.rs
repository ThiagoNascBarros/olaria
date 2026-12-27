//! Connects the Git panels to the repository.

use crate::views::editor::OutputSource;
use std::{path::PathBuf, pin::Pin, time::Duration};

use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Entity, Task, WeakEntity, Window,
    component::WindowExt as _,
};
use olaria_core::{
    dotnet::Dotnet,
    editing::document::Document,
    vcs::git::{
        Change, ChangeKind, Checkout, Configuration, GitError, LineAction, Repository, Stash,
        Status,
    },
};

use super::{Workspace, notify_error};
use crate::{
    dialogs::{Choice, Tone, ask},
    views::editor::{
        AfterCommit, Blocked, CommitRequest, DiffSource, EditorView, GitEvent, GitSource, ResetUndo,
    },
};

/// Boxed so that an operation can start another when it ends.
pub(super) type Operation = Pin<Box<dyn Future<Output = Result<(), GitError>> + Send>>;

#[derive(Default)]
pub(super) struct GitState {
    repository: Option<Repository>,
    refreshing: Option<Task<()>>,
    /// Another refresh was requested during the current one.
    again: bool,
    /// Diffs being loaded.
    showing: Option<Task<()>>,
    /// User command in progress.
    running: Option<Task<()>>,
    /// What the commit in progress asked to do after it.
    then: Option<AfterCommit>,
    /// Where the checkout in progress goes.
    pub(super) switching: Option<Checkout>,
    /// The file whose merge editor closes if the command in progress works.
    pub(super) merging: Option<PathBuf>,
    /// What the status bar offers to undo if the command in progress works.
    pub(super) offers: Option<Option<ResetUndo>>,
    /// The command in progress may take away files that are open.
    pub(super) leaves_files: bool,
    /// The operation in progress sends the branch.
    pub(super) sends: bool,
    /// Files with changes, for the error list.
    pub(super) changed: std::collections::HashSet<std::path::PathBuf>,
    /// Periodic refresh, for what changes outside Olaria.
    _timer: Option<Task<()>>,
}

/// Everything the panels show.
#[derive(Default)]
struct Snapshot {
    repository: Option<Repository>,
    status: Option<Status>,
    /// What changes when the history does.
    state: String,
    index: String,
    stashes: Vec<Stash>,
    configuration: Configuration,
    diff: Option<(DiffSource, String)>,
}

/// Files with changes in Git, for the tree's "Alterações pendentes". `None` outside a repository.
fn pending_files(snapshot: &Snapshot) -> Option<std::collections::HashSet<std::path::PathBuf>> {
    let root = snapshot.repository.as_ref()?.root();
    let status = snapshot.status.as_ref()?;
    let changes = status.staged.iter().chain(&status.changes).chain(&status.conflicts);
    Some(changes.map(|change| root.join(&change.path)).collect())
}

impl Snapshot {
    fn load(folder: &std::path::Path, diff: Option<DiffSource>) -> Result<Self, GitError> {
        let Some(repository) = Repository::find(folder)? else { return Ok(Self::default()) };
        let status = repository.status()?;
        let state = repository.references_state()?;
        let index = repository.index_state()?;
        let stashes = repository.stashes()?;
        let configuration = repository.configuration()?;
        let diff = diff
            .and_then(|source| Some((source.clone(), reload_diff(&repository, &source, &status)?)));
        Ok(Self {
            repository: Some(repository),
            status: Some(status),
            state,
            index,
            stashes,
            configuration,
            diff,
        })
    }
}

/// What the diff tab should show now, or `None` when it stays as it is.
fn reload_diff(repository: &Repository, source: &DiffSource, status: &Status) -> Option<String> {
    let (change, staged) = match source {
        DiffSource::Change(change, staged) => (change, staged),
        // The other side is on disk.
        DiffSource::Range(range, _) if range.to.is_none() => {
            return load_diff(repository, source).ok();
        }
        _ => return None,
    };
    let is_there = match staged {
        true => status.staged.contains(change),
        false => status.changes.contains(change),
    };
    match is_there {
        true => load_diff(repository, source).ok(),
        // Nothing left of it: committed, staged whole or discarded.
        false => Some(String::new()),
    }
}

fn load_diff(repository: &Repository, source: &DiffSource) -> Result<String, GitError> {
    match source {
        DiffSource::Change(change, staged) => repository.diff(change, *staged),
        DiffSource::Commit(commit) => repository.commit_diff(&commit.hash),
        DiffSource::Stash(stash) => repository.stash_diff(stash),
        DiffSource::CommitFile(commit, change) => repository.commit_file_diff(&commit.hash, change),
        DiffSource::Range(range, change) => repository.range_diff(range, change),
        // Autosave is what compares; nothing in the Git panel leads here.
        DiffSource::Disk(_) | DiffSource::Unmodified(_) | DiffSource::Files { .. } => {
            Ok(String::new())
        }
    }
}

impl Workspace {
    /// Starts tracking the repository of the open solution.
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
        // An operation of the previous solution has nowhere to show any more.
        self.disconnect(window, cx);
        if let Some(editor) = self.editor().cloned() {
            let connection = self.connection().clone();
            editor.update(cx, |editor, cx| editor.set_git_connection(connection, cx));
        }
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
                        let pending = pending_files(&snapshot);
                        this.git.changed = pending.clone().unwrap_or_default();
                        this.update_problem_files(cx);
                        let explorer = editor.read(cx).explorer().clone();
                        explorer.update(cx, |explorer, cx| explorer.set_pending(pending, cx));
                        let source = snapshot.repository.clone().map(|repository| GitSource {
                            repository,
                            state: snapshot.state,
                            index: snapshot.index,
                            configuration: snapshot.configuration,
                        });
                        this.git.repository = snapshot.repository;
                        editor.update(cx, |editor, cx| {
                            editor.set_git(snapshot.status, snapshot.stashes, source, cx);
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
            GitEvent::Create { ignore, commit } => {
                self.create_repository(ignore, commit, window, cx);
            }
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
            GitEvent::Commit(request) => self.commit(editor, request, window, cx),
            GitEvent::LoadLastMessage => self.load_last_message(editor, window, cx),
            GitEvent::ApplyLines { change, action, shown, lines } => {
                let busy = match action {
                    LineAction::Stage => "Preparando...",
                    LineAction::Unstage => "Retirando...",
                    LineAction::Discard => "Desfazendo...",
                };
                // Only what is on disk can be discarded, and a tab with changes would hide it.
                let save = action == LineAction::Discard;
                self.run_git(busy, save, window, cx, move |git| {
                    git.apply_lines(&change, action, &shown, &lines)
                });
            }
            GitEvent::StageLines(path, lines) => {
                self.run_git("Preparando...", true, window, cx, move |git| {
                    match git.unstaged_change(&path)? {
                        Some(change) => git.stage_block(&change, lines),
                        None => Ok(()),
                    }
                });
            }
            GitEvent::Stash { message, scope } => {
                self.run_git(STASHING, true, window, cx, move |git| git.stash(&message, scope));
            }
            GitEvent::ApplyStash(stash, remove) => {
                self.run_git("Aplicando...", true, window, cx, move |git| {
                    git.apply_stash(&stash, remove)
                });
            }
            GitEvent::DropStash(stash) => {
                self.run_git("Excluindo...", false, window, cx, move |git| git.drop_stash(&stash));
            }
            GitEvent::Fetch => self.fetch(window, cx),
            GitEvent::Pull => self.pull(window, cx),
            GitEvent::Push => self.push(editor, window, cx),
            GitEvent::Sync => self.sync(editor, window, cx),
            GitEvent::ShowDiff(DiffSource::Files { left, right, ignore_space }) => {
                self.compare_files(left, right, ignore_space, window, cx);
            }
            GitEvent::ShowDiff(source) => self.show_diff(editor, source, window, cx),
            GitEvent::OpenAt(path, line) => {
                self.open_file(editor, path, Some((line, 0)), window, cx);
            }
            GitEvent::Open(path) => {
                if let Some(repository) = &self.git.repository {
                    let path = repository.root().join(path);
                    self.open_file(editor, path, None, window, cx);
                }
            }
            GitEvent::OpenMerge(path) => self.open_merge(editor, path, window, cx),
            GitEvent::CloseMerge(path) => {
                editor.update(cx, |editor, cx| editor.close_merge(&path, window, cx));
            }
            GitEvent::AcceptMerge { path, document, text, solved } => {
                self.finish_merge("Salvando...", path, window, cx, move |git, path| {
                    git.save_merge(path, *document, &text, solved)
                });
            }
            GitEvent::TakeSide(path, side) => {
                self.finish_merge("Resolvendo...", path, window, cx, move |git, path| {
                    git.take_side(path, side)
                });
            }
            GitEvent::KeepFile(path) => {
                self.finish_merge("Resolvendo...", path, window, cx, |git, path| {
                    git.stage(&[path.to_path_buf()])
                });
            }
            GitEvent::DeleteFile(path) => {
                self.git.leaves_files = true;
                self.finish_merge("Resolvendo...", path, window, cx, |git, path| {
                    git.delete_conflicted(path)
                });
            }
            GitEvent::ShowCommitDetails(hash) => editor.update(cx, |editor, cx| {
                let panel = editor.show_git_repository(window, cx);
                panel.update(cx, |panel, cx| panel.select(hash, cx));
            }),
            GitEvent::ShowRepository => {
                editor.update(cx, |editor, cx| editor.show_git_repository(window, cx));
            }
            GitEvent::SaveRemote { previous, remote } => {
                self.run_git("Salvando...", false, window, cx, move |git| match previous {
                    Some(name) => git.edit_remote(&name, &remote),
                    None => git.add_remote(&remote),
                });
            }
            GitEvent::RemoveRemote(name) => {
                self.run_git("Removendo...", false, window, cx, move |git| {
                    git.remove_remote(&name)
                });
            }
            GitEvent::SetOptions(options) => {
                self.change_settings(|settings| settings.git = options, window, cx);
            }
            GitEvent::ShowSettings => {
                editor.update(cx, |editor, cx| editor.show_git_settings(window, cx));
            }
            GitEvent::CloseDiff => editor.update(cx, |editor, cx| editor.close_diff(window, cx)),
            event => self.on_branch_event(event, window, cx),
        }
    }

    pub(super) fn is_git_running(&self) -> bool {
        self.git.running.is_some()
    }

    pub(super) fn git_repository(&self) -> Option<&Repository> {
        self.git.repository.as_ref()
    }

    /// Runs a command and refreshes the panels and tabs. One at a time.
    ///
    /// `save` first writes the tabs' changes, for commands that touch the files.
    pub(super) fn run_git(
        &mut self,
        busy: &'static str,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        operation: impl FnOnce(&Repository) -> Result<(), GitError> + Send + 'static,
    ) {
        let Some(repository) = self.git.repository.clone() else { return };
        self.run_git_task(busy, save, window, cx, Box::pin(async move { operation(&repository) }));
    }

    pub(super) fn run_git_task(
        &mut self,
        busy: &'static str,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        operation: Operation,
    ) {
        if self.git.running.is_some() {
            return;
        }
        let Some(editor) = self.editor().cloned() else { return };
        let git = editor.read(cx).git().clone();
        git.update(cx, |git, cx| git.set_busy(Some(busy), cx));
        let dirty = if save { self.dirty(cx) } else { Vec::new() };
        // The field stays editable during the commit; only the message that was used may be cleared.
        let used = [COMMITTING, STASHING].contains(&busy).then(|| git.read(cx).message(cx));
        self.git.running = Some(cx.spawn_in(window, async move |this, cx| {
            let mut saved = true;
            for panel in dirty {
                saved = saved && Self::save_document(&this, &panel, cx).await;
            }
            let result = match saved {
                true => cx.background_spawn(operation).await,
                false => Ok(()),
            };
            Self::reload_changed(&this, cx).await;
            this.update_in(cx, |this, window, cx| {
                this.git.running = None;
                this.disconnect(window, cx);
                git.update(cx, |git, cx| {
                    git.set_busy(None, cx);
                    if let Some(used) = used.filter(|_| saved && result.is_ok()) {
                        git.committed(&used, window, cx);
                    }
                });
                let switching = this.git.switching.take();
                let merged = this.git.merging.take().filter(|_| saved && result.is_ok());
                if let Some(path) = merged {
                    editor.update(cx, |editor, cx| {
                        editor.close_merge(&path, window, cx);
                        // What comes next is there: another conflict, or finishing.
                        editor.show_git(window, cx);
                    });
                }
                let offers = this.git.offers.take().filter(|_| saved && result.is_ok());
                if let Some(undo) = offers {
                    editor.update(cx, |editor, cx| editor.set_reset_undo(undo, cx));
                }
                if std::mem::take(&mut this.git.leaves_files) {
                    this.close_missing(&editor, window, cx);
                }
                if std::mem::take(&mut this.git.sends) && saved && result.is_ok() {
                    editor.update(cx, |editor, cx| editor.offer_pull(window, cx));
                }
                let explorer = editor.read(cx).explorer().clone();
                explorer.update(cx, |explorer, cx| explorer.reload(cx));
                let then = this.git.then.take().filter(|_| saved && result.is_ok());
                match result {
                    Ok(()) => {}
                    Err(GitError::Cancelled) => {
                        this.log(OutputSource::Git, "Git: operação cancelada.", cx)
                    }
                    Err(error) => {
                        this.log(OutputSource::Git, format!("Git: {error}"), cx);
                        match (error, switching) {
                            (GitError::WouldOverwrite(files), Some(target)) => {
                                let blocked = Some(Blocked { target, files });
                                git.update(cx, |git, cx| git.set_blocked(blocked, cx));
                                editor.update(cx, |editor, cx| editor.show_git(window, cx));
                            }
                            (GitError::Conflicts, _) => {
                                editor.update(cx, |editor, cx| editor.show_git(window, cx));
                            }
                            (GitError::NotMerged(name), _) => {
                                git.update(cx, |git, cx| git.set_unmerged(Some(name), cx));
                            }
                            (GitError::Rejected, _) => {
                                git.update(cx, |git, cx| git.set_rejected(cx))
                            }
                            (error, _) => notify_error(error.to_string(), window, cx),
                        }
                    }
                }
                this.refresh_git(cx);
                this.discover_tests(cx);
                match then {
                    Some(AfterCommit::Push) => this.push(&editor, window, cx),
                    Some(AfterCommit::Sync) => this.sync(&editor, window, cx),
                    Some(AfterCommit::Nothing) | None => {}
                }
            })
            .ok();
        }));
    }

    fn commit(
        &mut self,
        editor: &Entity<EditorView>,
        request: CommitRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(status) = editor.read(cx).git().read(cx).status().cloned() else { return };
        let CommitRequest { message, amend, then } = request;
        if self.git.running.is_none() {
            self.git.then = Some(then);
        }
        self.run_git(COMMITTING, true, window, cx, move |git| {
            if amend {
                return git.amend(&message);
            }
            if status.staged.is_empty() {
                // Saving the tabs just now may have created new changes.
                let changes = git.status()?.changes;
                let paths: Vec<_> = changes.into_iter().map(|change| change.path).collect();
                git.stage(&paths)?;
            }
            git.commit(&message)
        });
    }

    fn load_last_message(
        &mut self,
        editor: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.git.repository.clone() else { return };
        let git = editor.read(cx).git().downgrade();
        let reading = cx.background_spawn(async move { repository.last_message() });
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(message) = reading.await {
                git.update_in(cx, |git, window, cx| git.set_last_message(message, window, cx)).ok();
            }
        })
        .detach();
    }

    fn create_repository(
        &mut self,
        ignore: bool,
        commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor() else { return };
        let root = editor.read(cx).solution().root.clone();
        let dotnet: Dotnet = self.dotnet.clone();
        let create = async move {
            let repository = Repository::create(&root)?;
            if ignore && !root.join(".gitignore").exists() {
                // Without it, `bin` and `obj` would go into the first commit. If it fails, the repository
                // stays valid and the user sees the folders in the list.
                dotnet.capture(&["new", "gitignore"], &root).ok();
            }
            if commit { repository.first_commit() } else { Ok(()) }
        };
        self.run_git_task("Criando...", false, window, cx, Box::pin(create));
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
        // Replacing the task discards the previous request, which could arrive after this one.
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

    /// Shows what changed on disk in tabs with no unsaved changes.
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
            // A deleted file stays in the tab, which is the only copy left.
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

pub(super) const COMMITTING: &str = "Confirmando...";
const STASHING: &str = "Guardando...";
