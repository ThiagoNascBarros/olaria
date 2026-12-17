//! Aba com as diferenças de um arquivo ou de um commit.

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _, Toggle},
        diff::{Diff, DiffEvent, DiffFile, DiffMode, DiffState},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::vcs::git::ChangeKind;

use super::{DiffSource, GitEvent};
use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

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
