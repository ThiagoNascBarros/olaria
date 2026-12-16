//! Painel do Git, histórico de commits e a aba de diferenças.

use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _, Toggle},
        diff::{Diff, DiffEvent, DiffFile, DiffMode, DiffState},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Textarea, TextareaState},
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use jiff::tz::TimeZone;
use olaria_core::vcs::git::{Branch, Change, ChangeKind, Commit, Status};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitEvent {
    Create,
    Stage(Vec<PathBuf>),
    Unstage(Vec<PathBuf>),
    Discard(Vec<Change>),
    Commit(String),
    Switch(String),
    CreateBranch,
    Fetch,
    Pull,
    Push,
    ShowDiff(DiffSource),
    Open(PathBuf),
    /// Grava o arquivo com os conflitos resolvidos e o prepara.
    Resolve {
        path: PathBuf,
        original: String,
        resolved: String,
    },
    CloseDiff,
}

/// De onde vêm as diferenças mostradas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffSource {
    Change(Change, bool),
    Commit(Commit),
    /// O disco e o que está em edição.
    Disk(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Conflicts,
    Staged,
    Changes,
}

pub struct GitPanel {
    /// `None` fora de um repositório.
    status: Option<Status>,
    /// Por que o repositório não pôde ser lido.
    problem: Option<SharedString>,
    branches: Vec<Branch>,
    busy: Option<&'static str>,
    message: Entity<TextareaState>,
    selected: Option<(Section, PathBuf)>,
    focus_handle: FocusHandle,
}

impl EventEmitter<GitEvent> for GitPanel {}
impl EventEmitter<PanelEvent> for GitPanel {}

fn change_color(kind: ChangeKind, cx: &App) -> Hsla {
    match kind {
        ChangeKind::Modified | ChangeKind::Renamed => cx.theme().warning,
        ChangeKind::Added | ChangeKind::Untracked => cx.theme().success,
        ChangeKind::Deleted | ChangeKind::Conflicted => cx.theme().danger,
    }
}

/// Um arquivo renomeado é, para o Git, a remoção de um nome e a criação de outro.
fn both_names(change: &Change) -> Vec<PathBuf> {
    change.original.iter().chain([&change.path]).cloned().collect()
}

impl GitPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let message = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 6).placeholder("Mensagem do commit")
        });
        cx.observe(&message, |_, _, cx| cx.notify()).detach();
        Self {
            status: None,
            problem: None,
            branches: Vec::new(),
            busy: None,
            message,
            selected: None,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn status(&self) -> Option<&Status> {
        self.status.as_ref()
    }

    pub fn set(&mut self, status: Option<Status>, branches: Vec<Branch>, cx: &mut Context<Self>) {
        if self.status != status || self.branches != branches {
            (self.status, self.branches) = (status, branches);
            cx.notify();
        }
    }

    pub fn set_busy(&mut self, busy: Option<&'static str>, cx: &mut Context<Self>) {
        self.busy = busy;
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

    fn can_commit(&self, cx: &App) -> bool {
        let has_changes = self.status.as_ref().is_some_and(|status| {
            status.conflicts.is_empty() && !(status.staged.is_empty() && status.changes.is_empty())
        });
        has_changes && self.busy.is_none() && !self.message.read(cx).value().trim().is_empty()
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        if self.can_commit(cx) {
            let message = self.message.read(cx).value().trim().to_owned();
            cx.emit(GitEvent::Commit(message));
        }
    }

    fn render_branch(&self, status: &Status, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = status.branch.clone().unwrap_or_else(|| "Sem branch".into());
        let this = cx.entity();
        let branches = self.branches.clone();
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
                    Button::new("branch")
                        .outline()
                        .small()
                        .icon(AppIcon::Branch)
                        .label(name)
                        .accessibility_label("Trocar de branch")
                        .disabled(is_busy)
                        .dropdown_caret(true)
                        .dropdown_menu(move |mut menu, _, _| {
                            let create = this.clone();
                            menu = menu.scrollable(true).max_h(px(420.)).item(
                                PopupMenuItem::new("Nova branch...").icon(AppIcon::Add).on_click(
                                    move |_, _, cx| {
                                        create.update(cx, |_, cx| cx.emit(GitEvent::CreateBranch));
                                    },
                                ),
                            );
                            menu = menu.separator();
                            for branch in branches.clone() {
                                let this = this.clone();
                                let label = match branch.is_remote {
                                    true => format!("{} (no servidor)", branch.name),
                                    false => branch.name.clone(),
                                };
                                menu = menu.item(
                                    PopupMenuItem::new(label).checked(branch.is_current).on_click(
                                        move |_, _, cx| {
                                            let event = GitEvent::Switch(branch.name.clone());
                                            this.update(cx, |_, cx| cx.emit(event));
                                        },
                                    ),
                                );
                            }
                            menu
                        }),
                ),
            )
            .child(command(
                "fetch",
                AppIcon::Sync,
                "Buscar novidades do servidor".into(),
                GitEvent::Fetch,
            ))
            .child(command("pull", AppIcon::ArrowDown, pull, GitEvent::Pull))
            .child(command("push", AppIcon::ArrowUp, push, GitEvent::Push))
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

    fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(problem) = self.problem.clone() {
            return div().p_3().text_color(cx.theme().danger).child(problem).into_any_element();
        }
        v_flex()
            .p_3()
            .gap_3()
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child("Esta solução não está em um repositório Git."),
            )
            .child(
                h_flex().child(
                    Button::new("create-repository")
                        .primary()
                        .small()
                        .label("Criar repositório")
                        .disabled(self.busy.is_some())
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(GitEvent::Create))),
                ),
            )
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = v_flex().size_full().bg(cx.theme().popover).track_focus(&self.focus_handle);
        let Some(status) = self.status.clone() else { return panel.child(self.render_empty(cx)) };
        let mut rows = self.render_section(Section::Conflicts, &status.conflicts, cx);
        rows.extend(self.render_section(Section::Staged, &status.staged, cx));
        rows.extend(self.render_section(Section::Changes, &status.changes, cx));
        let label = match status.staged.is_empty() {
            true => "Confirmar tudo",
            false => "Confirmar preparadas",
        };
        panel
            .child(
                v_flex()
                    .flex_none()
                    .p_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(self.render_branch(&status, cx))
                    .child(
                        div()
                            .id("commit-message")
                            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                let key = &event.keystroke;
                                if key.key == "enter" && key.modifiers.control {
                                    cx.stop_propagation();
                                    this.commit(cx);
                                }
                            }))
                            .child(Textarea::new(&self.message).aria_label("Mensagem do commit")),
                    )
                    .child(
                        Button::new("commit")
                            .primary()
                            .small()
                            .w_full()
                            .label(self.busy.unwrap_or(label))
                            .accessibility_label("Confirmar alterações")
                            .tooltip("Ctrl+Enter")
                            .disabled(!self.can_commit(cx))
                            .on_click(cx.listener(|this, _, _, cx| this.commit(cx))),
                    ),
            )
            .map(|panel| match rows.is_empty() {
                true => panel.child(
                    div()
                        .p_3()
                        .text_color(cx.theme().muted_foreground)
                        .child("Nenhuma alteração para confirmar."),
                ),
                false => panel.child(
                    v_flex().flex_1().min_h_0().py_1().overflow_y_scrollbar().children(rows),
                ),
            })
    }
}

/// Painel "Histórico", com os commits da branch atual.
pub struct HistoryPanel {
    commits: Vec<Commit>,
    selected: Option<String>,
    focus_handle: FocusHandle,
}

impl EventEmitter<GitEvent> for HistoryPanel {}
impl EventEmitter<PanelEvent> for HistoryPanel {}

impl HistoryPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { commits: Vec::new(), selected: None, focus_handle: cx.focus_handle() }
    }

    pub fn commits(&self) -> &[Commit] {
        &self.commits
    }

    pub fn set(&mut self, commits: Vec<Commit>, cx: &mut Context<Self>) {
        if commits != self.commits {
            self.commits = commits;
            cx.notify();
        }
    }

    fn render_commit(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let commit = self.commits[index].clone();
        let is_selected = self.selected.as_ref() == Some(&commit.hash);
        let muted = cx.theme().muted_foreground;
        let time = commit.time.to_zoned(TimeZone::system()).strftime("%d/%m/%Y %H:%M").to_string();
        let row = h_flex()
            .w_full()
            .gap_3()
            .child(
                div()
                    .flex_none()
                    .w(ui(64.))
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(cx.theme().primary)
                    .child(commit.short_hash().to_owned()),
            )
            .child(div().flex_1().min_w_0().truncate().child(commit.subject.clone()))
            .child(
                div()
                    .flex_none()
                    .w(ui(180.))
                    .truncate()
                    .text_color(muted)
                    .child(commit.author.clone()),
            )
            .child(div().flex_none().w(ui(130.)).text_color(muted).child(time));
        Button::new(("commit", index))
            .ghost()
            .w_full()
            .h(ui(26.))
            .px_3()
            .rounded(px(0.))
            .when(is_selected, |row| row.bg(cx.theme().list_active))
            .accessibility_label(format!("Commit: {}", commit.subject))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(commit.hash.clone());
                cx.emit(GitEvent::ShowDiff(DiffSource::Commit(commit.clone())));
                cx.notify();
            }))
            .child(row)
    }
}

impl BasePanel for HistoryPanel {
    fn panel_name(&self) -> &'static str {
        "history"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for HistoryPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Histórico"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for HistoryPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for HistoryPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = v_flex().size_full().bg(editor_background(cx)).track_focus(&self.focus_handle);
        if self.commits.is_empty() {
            return panel.child(
                div().p_3().text_color(cx.theme().muted_foreground).child("Nenhum commit ainda."),
            );
        }
        panel.child(
            uniform_list(
                "commits",
                self.commits.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range.map(|index| this.render_commit(index, cx)).collect::<Vec<_>>()
                }),
            )
            .flex_1(),
        )
    }
}

/// Aba com as diferenças de um arquivo ou de um commit.
pub struct DiffPanel {
    source: DiffSource,
    /// Texto que gerou o que está na tela, para não refazer à toa.
    patch: String,
    state: Entity<DiffState>,
    /// O que mostrar no lugar, como em um arquivo binário.
    notice: Option<SharedString>,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<GitEvent> for DiffPanel {}
impl EventEmitter<PanelEvent> for DiffPanel {}

impl DiffPanel {
    pub fn new(source: DiffSource, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| {
            DiffState::new([], cx).with_mode(DiffMode::Split).with_context_lines(Some(3))
        });
        let subscription = cx.subscribe(&state, |_, _, event: &DiffEvent, cx| {
            if matches!(event, DiffEvent::ConflictResolved(..)) {
                cx.notify();
            }
        });
        Self {
            source,
            patch: String::new(),
            state,
            notice: None,
            focus_handle: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    pub fn source(&self) -> &DiffSource {
        &self.source
    }

    /// Quantidade de arquivos na tela, para os testes.
    pub fn file_count(&self, cx: &App) -> usize {
        self.state.read(cx).files().len()
    }

    fn is_conflict(&self) -> bool {
        matches!(&self.source, DiffSource::Change(change, _) if change.kind == ChangeKind::Conflicted)
    }

    /// Mostra outra coisa. `text` é um patch, ou o arquivo inteiro quando há conflitos.
    pub fn show(&mut self, source: DiffSource, text: String, cx: &mut Context<Self>) {
        if source == self.source && text == self.patch {
            return;
        }
        self.source = source;
        let parsed = match &self.source {
            DiffSource::Change(change, _) if change.kind == ChangeKind::Conflicted => {
                DiffFile::parse_conflicts(change.path.display().to_string(), &text)
                    .map(|file| vec![file])
            }
            _ => DiffFile::parse(&text),
        };
        self.patch = text;
        self.notice = match &parsed {
            Ok(files) if files.is_empty() => Some("Nenhuma diferença no texto.".into()),
            Ok(_) => None,
            Err(error) => {
                Some(format!("Não foi possível ler as diferenças: {}", error.message()).into())
            }
        };
        let files = parsed.unwrap_or_default();
        self.state.update(cx, |state, cx| state.set_files(files, cx));
        cx.notify();
    }

    fn title_text(&self) -> String {
        match &self.source {
            DiffSource::Change(change, _) => {
                let name = change.path.file_name().unwrap_or_default().to_string_lossy();
                let what = if self.is_conflict() { "conflitos" } else { "alterações" };
                format!("{name} ({what})")
            }
            DiffSource::Commit(commit) => format!("Commit {}", commit.short_hash()),
            DiffSource::Disk(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("{name} (disco e edição)")
            }
        }
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_split = self.state.read(cx).mode() == DiffMode::Split;
        let set_mode = |mode| {
            cx.listener(move |this: &mut Self, _: &bool, _, cx| {
                this.state.update(cx, |state, cx| state.set_mode(mode, cx));
                cx.notify();
            })
        };
        let description = match &self.source {
            DiffSource::Change(change, true) => format!("{} (preparada)", change.path.display()),
            DiffSource::Change(change, false) => change.path.display().to_string(),
            DiffSource::Commit(commit) => format!("{}, por {}", commit.subject, commit.author),
            DiffSource::Disk(_) => "À esquerda, o disco; à direita, a sua edição".to_owned(),
        };
        let resolved = match &self.source {
            DiffSource::Change(change, _) if self.is_conflict() => {
                let text = self.state.read(cx).resolved_text(&change.path.display().to_string());
                Some((change.path.clone(), text))
            }
            _ => None,
        };
        h_flex()
            .flex_none()
            .px_3()
            .py_1p5()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(description),
            )
            .map(|bar| match resolved {
                Some((path, text)) => bar.child(
                    Button::new("resolve")
                        .primary()
                        .small()
                        .label("Salvar resolução")
                        .tooltip("Escolha um lado em cada conflito")
                        .disabled(text.is_none())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(text) = text.clone() {
                                cx.emit(GitEvent::Resolve {
                                    path: path.clone(),
                                    original: this.patch.clone(),
                                    resolved: text,
                                });
                            }
                        })),
                ),
                None => bar
                    .child(
                        Toggle::new("split")
                            .small()
                            .label("Lado a lado")
                            .checked(is_split)
                            .on_click(set_mode(DiffMode::Split)),
                    )
                    .child(
                        Toggle::new("unified")
                            .small()
                            .label("Unificado")
                            .checked(!is_split)
                            .on_click(set_mode(DiffMode::Unified)),
                    ),
            })
    }
}

impl BasePanel for DiffPanel {
    fn panel_name(&self) -> &'static str {
        "diff"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for DiffPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.title_text();
        h_flex().gap_1p5().child(title.clone()).child(
            div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                Button::new("close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                    .accessibility_label(format!("Fechar {title}"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(GitEvent::CloseDiff);
                    })),
            ),
        )
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for DiffPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DiffPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(self.render_bar(cx))
            .map(|panel| match self.notice.clone() {
                Some(notice) => {
                    panel.child(div().p_3().text_color(cx.theme().muted_foreground).child(notice))
                }
                None => {
                    panel.child(div().flex_1().min_h_0().child(Diff::new(&self.state).size_full()))
                }
            })
    }
}
