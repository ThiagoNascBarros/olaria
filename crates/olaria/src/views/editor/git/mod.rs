//! Git panel and the diff tab.

mod banners;
mod blocks;
mod commit_box;
mod create;
mod diff;
mod merge;
mod stashes;

pub use banners::Blocked;
pub use commit_box::{AfterCommit, CommitRequest};
pub use diff::DiffPanel;
pub use merge::MergePanel;

use std::{collections::HashSet, ops::Range, path::PathBuf};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StyleRefinement, Styled as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::TextareaState,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::{
    config::settings::GitOptions,
    editing::document::Document,
    vcs::git::{
        Change, ChangeKind, Checkout, Commit, InTheWay, LineAction, Lines, MergeSide, NewBranch,
        NewTag, Operation, Range as GitRange, Remote, Repository, ResetMode, Stash, StashScope,
        Status,
    },
};

use super::ResetUndo;
use crate::{
    assets::AppIcon,
    theme::ui,
    views::{
        branch_picker::{BranchPicker, PickerPlace, branch_popover},
        connection::ConnectionView,
        pull_requests::PullsPage,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitEvent {
    /// Creates the repository, maybe with .NET's `.gitignore` and a first commit.
    Create {
        ignore: bool,
        commit: bool,
    },
    Stage(Vec<PathBuf>),
    Unstage(Vec<PathBuf>),
    Discard(Vec<Change>),
    Commit(CommitRequest),
    /// "Corrigir" wants the message of the last commit.
    LoadLastMessage,
    /// Stages, unstages or discards only some lines of a change, chosen from the patch `shown`.
    ApplyLines {
        change: Change,
        action: LineAction,
        shown: String,
        lines: Lines,
    },
    /// Stages the change of a file that is at these lines, starting at 1.
    StageLines(PathBuf, Range<usize>),
    Stash {
        message: String,
        scope: StashScope,
    },
    /// With `true`, the stash also goes away.
    ApplyStash(Stash, bool),
    DropStash(Stash),
    Switch(Checkout),
    /// After asking what to do with the changes in the way.
    SwitchAnyway(Checkout, InTheWay),
    CreateBranch(NewBranch),
    RenameBranch {
        branch: String,
        new: String,
    },
    DeleteBranch {
        branch: String,
        /// Even with commits that are nowhere else.
        force: bool,
    },
    DeleteRemoteBranch {
        remote: String,
        name: String,
    },
    SetUpstream {
        branch: String,
        upstream: Option<String>,
    },
    /// Joins this branch into the current one.
    Merge(String),
    /// Puts the current branch on top of this one.
    Rebase(String),
    /// Repeats these commits, the oldest first, on the current branch.
    CherryPick(Vec<String>),
    Revert(String),
    /// Takes the current branch to this commit.
    Reset {
        commit: String,
        mode: ResetMode,
    },
    UndoReset(ResetUndo),
    CreateTag(NewTag),
    DeleteTag(String),
    PushTag {
        remote: String,
        name: String,
    },
    DeleteRemoteTag {
        remote: String,
        name: String,
    },
    /// Lists what changed between two points of the history.
    Compare(GitRange),
    /// The tab with the pull requests, at one of its pages.
    ShowPulls(PullsPage),
    /// Brings the branch of a pull request and checks it out. `branch` is `None` when it is in
    /// someone else's repository.
    CheckoutPull {
        remote: String,
        number: u64,
        branch: Option<String>,
    },
    /// With the message for the commit, for a merge.
    ContinueOperation(Operation, Option<String>),
    SkipStep(Operation),
    AbortOperation(Operation),
    Fetch,
    Pull,
    Push,
    /// Receives and then sends.
    Sync,
    /// Adds a remote, or changes the one that was called `previous`.
    SaveRemote {
        previous: Option<String>,
        remote: Remote,
    },
    RemoveRemote(String),
    SetOptions(GitOptions),
    /// The tab with the remotes.
    ShowSettings,
    ShowDiff(DiffSource),
    /// The window with the branches and the history.
    ShowRepository,
    /// A commit in "Repositório Git".
    ShowCommitDetails(String),
    Open(PathBuf),
    /// Opens the merge editor for a file with conflicts.
    OpenMerge(PathBuf),
    CloseMerge(PathBuf),
    /// Writes the result of the merge editor, and stages it when nothing is left to solve.
    AcceptMerge {
        path: PathBuf,
        document: Box<Document>,
        text: String,
        solved: bool,
    },
    /// Solves a conflict with the whole file of one side.
    TakeSide(PathBuf, MergeSide),
    /// Solves a conflict where one side deleted the file.
    KeepFile(PathBuf),
    DeleteFile(PathBuf),
    CloseDiff,
    /// Opens a file at a line, from the "Abrir" buttons of a comparison.
    OpenAt(PathBuf, u32),
}

/// Where the displayed differences come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffSource {
    Change(Change, bool),
    Commit(Commit),
    /// What a commit changed in one file.
    CommitFile(Commit, Change),
    /// One of the files of a comparison.
    Range(GitRange, Change),
    Stash(Stash),
    /// The disk and what is being edited.
    Disk(PathBuf),
    /// The last commit and what is being edited (OLARIA-059).
    Unmodified(PathBuf),
    /// Two files Git may know nothing about, from "Comparar com…" (OLARIA-040).
    Files {
        left: PathBuf,
        right: PathBuf,
        ignore_space: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Conflicts,
    Staged,
    Changes,
}

pub struct GitPanel {
    /// `None` outside a repository.
    status: Option<Status>,
    /// Why the repository could not be read.
    problem: Option<SharedString>,
    picker: Entity<BranchPicker>,
    /// A checkout that waits for what to do with the changes.
    blocked: Option<Blocked>,
    losing: Option<banners::Losing>,
    unmerged: Option<String>,
    /// The message of a merge that started, to go to the field in the next drawing.
    suggested: Option<SharedString>,
    /// The last suggestion, which leaves with the merge if nobody changed it.
    offered: Option<SharedString>,
    busy: Option<&'static str>,
    message: Entity<TextareaState>,
    /// "Corrigir" is on.
    amend: bool,
    /// The message "Corrigir" brought.
    last_message: Option<SharedString>,
    stashes: Vec<Stash>,
    stashes_open: bool,
    /// The stash waiting for a confirmation to be deleted.
    dropping: Option<String>,
    selected: Option<(Section, PathBuf)>,
    /// What an operation with the server is doing and asks.
    connection: Option<Entity<ConnectionView>>,
    /// The last push was refused, because the server has more commits.
    rejected: bool,
    /// The branch just sent, which may become a pull request.
    pull_offer: Option<String>,
    /// The branches "Agora não" was said about.
    declined: HashSet<String>,
    new_repository: create::NewRepository,
    focus_handle: FocusHandle,
}

impl EventEmitter<GitEvent> for GitPanel {}
impl EventEmitter<PanelEvent> for GitPanel {}

pub fn change_color(kind: ChangeKind, cx: &App) -> Hsla {
    match kind {
        ChangeKind::Modified | ChangeKind::Renamed => cx.theme().warning,
        ChangeKind::Added | ChangeKind::Untracked => cx.theme().success,
        ChangeKind::Deleted | ChangeKind::Conflicted => cx.theme().danger,
    }
}

/// To Git, a renamed file is the removal of one name and the creation of another.
fn both_names(change: &Change) -> Vec<PathBuf> {
    change.original.iter().chain([&change.path]).cloned().collect()
}

impl GitPanel {
    pub fn picker(&self) -> &Entity<BranchPicker> {
        &self.picker
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let message = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 6).placeholder("Mensagem do commit")
        });
        cx.observe(&message, |_, _, cx| cx.notify()).detach();
        let picker = cx.new(|cx| BranchPicker::new(window, cx));
        cx.observe(&picker, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&picker, |_, _, event: &GitEvent, cx| cx.emit(event.clone())).detach();
        Self {
            status: None,
            problem: None,
            picker,
            blocked: None,
            losing: None,
            unmerged: None,
            suggested: None,
            offered: None,
            busy: None,
            message,
            amend: false,
            last_message: None,
            stashes: Vec::new(),
            stashes_open: true,
            dropping: None,
            selected: None,
            connection: None,
            rejected: false,
            pull_offer: None,
            declined: HashSet::new(),
            new_repository: Default::default(),
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn status(&self) -> Option<&Status> {
        self.status.as_ref()
    }

    pub fn set(
        &mut self,
        status: Option<Status>,
        stashes: Vec<Stash>,
        repository: Option<Repository>,
        cx: &mut Context<Self>,
    ) {
        self.picker.update(cx, |picker, _| picker.set_repository(repository));
        if self.status != status || self.stashes != stashes {
            let operation = |status: &Option<Status>| status.as_ref()?.operation.clone();
            let started = operation(&status).filter(|_| operation(&self.status).is_none());
            if let Some(message) = started.and_then(|it| it.message) {
                self.suggested = Some(message.into());
            }
            if operation(&status).is_none() {
                self.suggested = self.offered.is_some().then(SharedString::default);
                self.losing = self.losing.filter(|it| *it != banners::Losing::Operation);
            }
            (self.status, self.stashes) = (status, stashes);
            cx.notify();
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    pub fn set_busy(&mut self, busy: Option<&'static str>, cx: &mut Context<Self>) {
        self.rejected &= busy.is_none();
        self.blocked = self.blocked.take().filter(|_| busy.is_none());
        self.busy = busy;
        cx.notify();
    }

    pub fn set_connection(&mut self, connection: Entity<ConnectionView>, cx: &mut Context<Self>) {
        self.connection = Some(connection);
        cx.notify();
    }

    /// Offers to create a pull request from a branch that was just sent.
    pub fn offer_pull(&mut self, branch: String, cx: &mut Context<Self>) {
        self.pull_offer = Some(branch).filter(|it| !self.declined.contains(it));
        cx.notify();
    }

    pub fn set_rejected(&mut self, cx: &mut Context<Self>) {
        self.rejected = true;
        cx.notify();
    }

    pub fn set_problem(&mut self, problem: Option<SharedString>, cx: &mut Context<Self>) {
        if self.problem != problem {
            self.problem = problem;
            cx.notify();
        }
    }

    pub fn message(&self, cx: &App) -> SharedString {
        self.message.read(cx).value()
    }

    pub fn clear_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.message.update(cx, |message, cx| message.set_value("", window, cx));
    }

    fn render_branch(&self, status: &Status, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = status.branch.clone().unwrap_or_else(|| "Sem branch".into());
        let is_busy = self.busy.is_some();
        let command = |id: &'static str, icon: AppIcon, hint: String, event: GitEvent| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(hint.clone())
                .accessibility_label(hint)
                .disabled(is_busy)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
        };
        let pull = match status.behind {
            0 => "Receber do servidor".to_owned(),
            count => format!("Receber {count} do servidor"),
        };
        let push = match (status.upstream.is_some(), status.ahead) {
            (false, _) => "Publicar a branch".to_owned(),
            (true, 0) => "Enviar ao servidor".to_owned(),
            (true, count) => format!("Enviar {count} ao servidor"),
        };
        h_flex()
            .gap_1()
            .child(
                div().flex_1().min_w_0().child(
                    branch_popover(
                        &self.picker,
                        PickerPlace::Panel,
                        Button::new("branch")
                            .outline()
                            .small()
                            .w_full()
                            .icon(AppIcon::Branch)
                            .label(name)
                            .accessibility_label("Trocar de branch")
                            .disabled(is_busy)
                            .dropdown_caret(true),
                        cx,
                    )
                    .trigger_style(StyleRefinement::default().w_full()),
                ),
            )
            .child(command(
                "fetch",
                AppIcon::CloudArrowDown,
                "Buscar novidades do servidor".into(),
                GitEvent::Fetch,
            ))
            .child(command("pull", AppIcon::ArrowDown, pull, GitEvent::Pull))
            .child(command("push", AppIcon::ArrowUp, push, GitEvent::Push))
            .child(command(
                "sync",
                AppIcon::ArrowUpDown,
                "Sincronizar: receber e enviar".into(),
                GitEvent::Sync,
            ))
    }

    fn render_section(
        &self,
        section: Section,
        changes: &[Change],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if changes.is_empty() {
            return Vec::new();
        }
        let paths: Vec<_> = changes.iter().flat_map(both_names).collect();
        let (title, hint, icon, event) = match section {
            Section::Conflicts => ("Conflitos", "", AppIcon::Warning, None),
            Section::Staged => {
                ("Preparadas", "Retirar todas", AppIcon::Subtract, Some(GitEvent::Unstage(paths)))
            }
            Section::Changes => {
                ("Alterações", "Preparar todas", AppIcon::Add, Some(GitEvent::Stage(paths)))
            }
        };
        let is_busy = self.busy.is_some();
        let header = h_flex()
            .h(ui(28.))
            .px_2()
            .child(div().flex_1().font_semibold().child(format!("{title} ({})", changes.len())))
            .children(event.map(|event| {
                Button::new(SharedString::from(hint))
                    .ghost()
                    .xsmall()
                    .icon(icon)
                    .tooltip(hint)
                    .accessibility_label(hint)
                    .disabled(is_busy)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
            }));
        let mut rows = vec![header.into_any_element()];
        for (index, change) in changes.iter().enumerate() {
            rows.push(self.render_change(section, index, change, cx));
        }
        rows
    }

    fn render_change(
        &self,
        section: Section,
        index: usize,
        change: &Change,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = change.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let folder = change.path.parent().unwrap_or(&change.path).display().to_string();
        let key = (section, change.path.clone());
        let is_selected = self.selected.as_ref() == Some(&key);
        let is_busy = self.busy.is_some();
        let source = DiffSource::Change(change.clone(), section == Section::Staged);
        let path = change.path.clone();
        let action = |verb: &'static str, icon: AppIcon, event: GitEvent| {
            Button::new(SharedString::from(format!("{verb}-{section:?}-{index}")))
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(verb)
                .accessibility_label(format!("{verb} {name}"))
                .disabled(is_busy)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
        };
        let one = both_names(change);
        let actions = match section {
            Section::Conflicts => {
                vec![action("Marcar como resolvido", AppIcon::Checkmark, GitEvent::Stage(one))]
            }
            Section::Staged => vec![action("Retirar", AppIcon::Subtract, GitEvent::Unstage(one))],
            Section::Changes => {
                let discard = GitEvent::Discard(vec![change.clone()]);
                vec![
                    action("Descartar", AppIcon::Undo, discard),
                    action("Preparar", AppIcon::Add, GitEvent::Stage(one)),
                ]
            }
        };
        h_flex()
            .w_full()
            .h(ui(26.))
            .pr_1()
            .when(is_selected, |row| row.bg(cx.theme().list_active))
            .child(
                Button::new(SharedString::from(format!("change-{section:?}-{index}")))
                    .ghost()
                    .flex_1()
                    .min_w_0()
                    .h(ui(26.))
                    .px_2()
                    .rounded(px(0.))
                    .accessibility_label(match section {
                        Section::Conflicts => format!("Conflito: {name}"),
                        Section::Staged => format!("Preparada: {name}"),
                        Section::Changes => format!("Alteração: {name}"),
                    })
                    .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, _, cx| {
                        this.selected = Some(key.clone());
                        cx.emit(match event.click_count() {
                            _ if section == Section::Conflicts => GitEvent::OpenMerge(path.clone()),
                            2 => GitEvent::Open(path.clone()),
                            _ => GitEvent::ShowDiff(source.clone()),
                        });
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(
                                div()
                                    .flex_none()
                                    .w(ui(14.))
                                    .font_semibold()
                                    .text_color(change_color(change.kind, cx))
                                    .child(change.kind.letter()),
                            )
                            .child(div().flex_none().max_w(ui(200.)).truncate().child(name.clone()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(folder),
                            ),
                    ),
            )
            .children(actions)
            .into_any_element()
    }
}

impl BasePanel for GitPanel {
    fn panel_name(&self) -> &'static str {
        "git"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for GitPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.as_ref();
        let count = status.map_or(0, |status| {
            let mut paths: Vec<_> = [&status.staged, &status.changes, &status.conflicts]
                .into_iter()
                .flatten()
                .map(|change| &change.path)
                .collect();
            paths.sort();
            paths.dedup();
            paths.len()
        });
        match count {
            0 => SharedString::from("Git"),
            count => format!("Git ({count})").into(),
        }
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for GitPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for GitPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(text) = self.suggested.take()
            && (self.message(cx).is_empty() || Some(self.message(cx)) == self.offered)
        {
            self.offered = Some(text.clone()).filter(|text| !text.is_empty());
            self.message.update(cx, |message, cx| message.set_value(text, window, cx));
        }
        let panel = v_flex().size_full().bg(cx.theme().popover).track_focus(&self.focus_handle);
        let Some(status) = self.status.clone() else { return panel.child(self.render_empty(cx)) };
        let mut rows = self.render_section(Section::Conflicts, &status.conflicts, cx);
        rows.extend(self.render_section(Section::Staged, &status.staged, cx));
        rows.extend(self.render_section(Section::Changes, &status.changes, cx));
        let is_clean = rows.is_empty();
        panel
            .child(
                v_flex()
                    .flex_none()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(self.render_branch(&status, cx))
                    .children(self.connection.clone())
                    .children(self.render_blocked(cx))
                    .children(self.render_operation(&status, cx))
                    .children(self.rejected.then(|| self.render_rejected(cx)))
                    .children(self.render_pull_offer(cx))
                    .child(self.render_commit(&status, cx)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .py_1()
                    .overflow_y_scrollbar()
                    .children(is_clean.then(|| {
                        div()
                            .p_3()
                            .text_color(cx.theme().muted_foreground)
                            .child("Nenhuma alteração para confirmar.")
                    }))
                    .children(rows)
                    .children(self.render_stashes(cx)),
            )
    }
}
