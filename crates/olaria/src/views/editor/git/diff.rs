//! Tab with the differences of a file or a commit.

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _, Toggle},
        diff::{DiffEvent, DiffFile, DiffMode, DiffSide, DiffState},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::vcs::git::{Block, ChangeKind, Comparison, blocks, count_changes};

use super::{DiffSource, GitEvent};
use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

/// Tab with the differences of a file or a commit.
pub struct DiffPanel {
    pub(super) source: DiffSource,
    /// Text that produced what is on screen, to avoid redoing it needlessly.
    pub(super) patch: String,
    /// The blocks of changed lines of a change that can be staged in parts.
    pub(super) blocks: Vec<Block>,
    /// The block waiting for a confirmation to leave the file.
    pub(super) discarding: Option<usize>,
    pub(super) state: Entity<DiffState>,
    /// What to show instead, as for a binary file.
    pub(super) notice: Option<SharedString>,
    /// Blocks of changed lines in a comparison of two files: "3 diferenças".
    changes: usize,
    /// Whether each side of a comparison came from a tab with unsaved changes.
    unsaved: [bool; 2],
    /// Whether anything was shown yet: before that, an empty patch is not "the same".
    loaded: bool,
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
            let shows_on_bar = matches!(
                event,
                DiffEvent::ConflictResolved(..)
                    | DiffEvent::SelectionChanged(_)
                    | DiffEvent::SelectionEnded(_)
            );
            if shows_on_bar {
                cx.notify();
            }
        });
        Self {
            source,
            patch: String::new(),
            blocks: Vec::new(),
            discarding: None,
            state,
            notice: None,
            changes: 0,
            unsaved: [false; 2],
            loaded: false,
            focus_handle: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    pub fn source(&self) -> &DiffSource {
        &self.source
    }

    /// Number of files on screen, for tests.
    pub fn file_count(&self, cx: &App) -> usize {
        self.state.read(cx).files().len()
    }

    fn is_conflict(&self) -> bool {
        matches!(&self.source, DiffSource::Change(change, _) if change.kind == ChangeKind::Conflicted)
    }

    /// Shows the comparison of two files: the patch, or why there is none.
    pub fn show_comparison(
        &mut self,
        source: DiffSource,
        comparison: Comparison,
        unsaved: [bool; 2],
        cx: &mut Context<Self>,
    ) {
        self.unsaved = unsaved;
        match comparison {
            Comparison::Patch(patch) => {
                self.changes = count_changes(&patch);
                self.show(source, patch, cx);
            }
            Comparison::NotText(notice) => {
                // A patch shown later must be shown, even if it is the same as before.
                self.loaded = false;
                self.source = source;
                self.patch.clear();
                self.changes = 0;
                self.notice = Some(notice.into());
                self.state.update(cx, |state, cx| state.set_files([], cx));
                cx.notify();
            }
        }
    }

    /// Blocks of changed lines on screen, for tests.
    pub fn change_count(&self) -> usize {
        self.changes
    }

    pub fn notice(&self) -> Option<&SharedString> {
        self.notice.as_ref()
    }

    pub fn mode(&self, cx: &App) -> DiffMode {
        self.state.read(cx).mode()
    }

    /// Shows something else. `text` is a patch, or the whole file when there are conflicts.
    pub fn show(&mut self, source: DiffSource, text: String, cx: &mut Context<Self>) {
        if self.loaded && source == self.source && text == self.patch {
            return;
        }
        self.loaded = true;
        if !matches!(source, DiffSource::Files { .. }) {
            self.unsaved = [false; 2];
        }
        self.source = source;
        let parsed = match &self.source {
            DiffSource::Change(change, _) if change.kind == ChangeKind::Conflicted => {
                DiffFile::parse_conflicts(change.path.display().to_string(), &text)
                    .map(|file| vec![file])
            }
            _ => DiffFile::parse(&text),
        };
        self.blocks = match &self.source {
            DiffSource::Change(change, _) if change.kind != ChangeKind::Conflicted => blocks(&text),
            _ => Vec::new(),
        };
        self.discarding = None;
        self.patch = text;
        let same = match &self.source {
            DiffSource::Files { .. } => "Os arquivos são iguais.",
            _ => "Nenhuma diferença no texto.",
        };
        self.notice = match &parsed {
            Ok(files) if files.is_empty() => Some(same.into()),
            Ok(_) => None,
            Err(error) => {
                Some(format!("Não foi possível ler as diferenças: {}", error.message()).into())
            }
        };
        let files = parsed.unwrap_or_default();
        self.state.update(cx, |state, cx| state.set_files(files, cx));
        cx.notify();
    }

    pub fn title_text(&self) -> String {
        match &self.source {
            DiffSource::Change(change, _) => {
                let name = change.path.file_name().unwrap_or_default().to_string_lossy();
                let what = if self.is_conflict() { "conflitos" } else { "alterações" };
                format!("{name} ({what})")
            }
            DiffSource::Commit(commit) => format!("Commit {}", commit.short_hash()),
            DiffSource::CommitFile(commit, change) => {
                let name = change.path.file_name().unwrap_or_default().to_string_lossy();
                format!("{name} ({})", commit.short_hash())
            }
            DiffSource::Stash(stash) => format!("Guardado: {}", stash.message),
            DiffSource::Disk(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("{name} (disco e edição)")
            }
            DiffSource::Unmodified(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("{name} (não modificado e edição)")
            }
            DiffSource::Files { left, right, .. } => {
                let name = |path: &std::path::Path, unsaved: bool| {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    match unsaved {
                        true => format!("{name} (não salvo)"),
                        false => name.into_owned(),
                    }
                };
                format!("{} ↔ {}", name(left, self.unsaved[0]), name(right, self.unsaved[1]))
            }
        }
    }

    /// F8 and Shift+F8, as in Visual Studio's difference window.
    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if keystroke.key != "f8" || keystroke.modifiers.control || keystroke.modifiers.alt {
            return;
        }
        self.step(!keystroke.modifiers.shift, cx);
        cx.stop_propagation();
    }

    /// Goes to the next or the previous block of changes.
    pub fn step(&mut self, next: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| match next {
            true => state.next_change(cx),
            false => state.previous_change(cx),
        });
    }

    /// The bar of a comparison of two files: mode, spaces, the way between the differences and
    /// opening each side.
    fn render_compare_bar(
        &self,
        left: &std::path::Path,
        right: &std::path::Path,
        ignore_space: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_split = self.state.read(cx).mode() == DiffMode::Split;
        let set_mode = |mode| {
            cx.listener(move |this: &mut Self, _: &bool, _, cx| {
                this.state.update(cx, |state, cx| state.set_mode(mode, cx));
                cx.notify();
            })
        };
        let toggled = DiffSource::Files {
            left: left.to_path_buf(),
            right: right.to_path_buf(),
            ignore_space: !ignore_space,
        };
        let count = match self.changes {
            1 => "1 diferença".to_owned(),
            count => format!("{count} diferenças"),
        };
        let has_changes = self.changes > 0;
        let open = |id: &'static str, path: &std::path::Path, side: DiffSide| {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let path = path.to_path_buf();
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::new(AppIcon::DocumentText))
                .label(name.clone())
                .tooltip(format!("Abrir {name} na diferença atual"))
                .accessibility_label(format!("Abrir {name}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let line = this.state.read(cx).top_visible_line(side).map(|at| at.line());
                    let line = line.unwrap_or(1).saturating_sub(1) as u32;
                    cx.emit(GitEvent::OpenAt(path.clone(), line));
                }))
        };
        h_flex()
            .flex_none()
            .px_3()
            .py_1p5()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(open("open-left", left, DiffSide::Original))
            .child(div().text_color(cx.theme().muted_foreground).child("↔"))
            .child(open("open-right", right, DiffSide::Modified))
            .child(div().flex_1())
            .child(
                div()
                    .id("diff-count")
                    .aria_label(count.clone())
                    .text_color(cx.theme().muted_foreground)
                    .child(count)
                    .test_support(),
            )
            .child(
                Button::new("previous-change")
                    .ghost()
                    .small()
                    .icon(Icon::new(AppIcon::ArrowUp))
                    .tooltip("Diferença anterior (Shift+F8)")
                    .accessibility_label("Diferença anterior")
                    .disabled(!has_changes)
                    .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
            )
            .child(
                Button::new("next-change")
                    .ghost()
                    .small()
                    .icon(Icon::new(AppIcon::ArrowDown))
                    .tooltip("Próxima diferença (F8)")
                    .accessibility_label("Próxima diferença")
                    .disabled(!has_changes)
                    .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
            )
            .child(
                Toggle::new("ignore-space")
                    .small()
                    .label("Ignorar espaços")
                    .checked(ignore_space)
                    .on_click(cx.listener(move |_, _: &bool, _, cx| {
                        cx.emit(GitEvent::ShowDiff(toggled.clone()));
                    })),
            )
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
                    .label("Em linha")
                    .checked(!is_split)
                    .on_click(set_mode(DiffMode::Unified)),
            )
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selection = self.render_selection(cx);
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
            DiffSource::CommitFile(commit, change) => {
                format!("{}: {}, por {}", change.path.display(), commit.subject, commit.author)
            }
            DiffSource::Stash(stash) => format!("{}, em {}", stash.message, stash.branch),
            DiffSource::Disk(_) => "À esquerda, o disco; à direita, a sua edição".to_owned(),
            DiffSource::Unmodified(_) => {
                "À esquerda, o último commit; à direita, a sua edição".to_owned()
            }
            DiffSource::Files { .. } => String::new(),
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
                    .children(selection)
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
                            .label("Em linha")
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
    /// The name on the document tab bar, which draws its own tabs.
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.title_text().into())
    }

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
            .capture_key_down(cx.listener(Self::on_key))
            .map(|panel| match self.source.clone() {
                DiffSource::Files { left, right, ignore_space } => {
                    panel.child(self.render_compare_bar(&left, &right, ignore_space, cx))
                }
                _ => panel.child(self.render_bar(cx)),
            })
            .map(|panel| match self.notice.clone() {
                Some(notice) => panel.child(
                    div()
                        .id("diff-notice")
                        .aria_label(notice.clone())
                        .p_3()
                        .text_color(cx.theme().muted_foreground)
                        .child(notice)
                        .test_support(),
                ),
                None => {
                    panel.child(div().flex_1().min_h_0().child(self.render_diff(cx).size_full()))
                }
            })
    }
}
