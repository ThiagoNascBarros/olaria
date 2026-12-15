//! Uma aba do editor.

use std::ffi::OsStr;

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Editor, EditorState, InputEvent, TabSize},
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::document::Document;

use crate::assets::AppIcon;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentEvent {
    /// A aba passou a ser a que recebe os comandos.
    Activated,
    CloseRequested,
}

pub struct DocumentPanel {
    document: Document,
    editor: Entity<EditorState>,
    /// Texto que está no disco, para saber se há alteração a salvar.
    saved: SharedString,
    dirty: bool,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<DocumentEvent> for DocumentPanel {}
impl EventEmitter<PanelEvent> for DocumentPanel {}

impl DocumentPanel {
    pub fn new(
        document: Document,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = SharedString::from(text);
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language_of(&document))
                .line_number(true)
                .soft_wrap(false)
                .tab_size(TabSize { tab_size: 4, hard_tabs: false })
                .default_value(saved.clone())
        });
        let subscriptions = [
            cx.subscribe(&editor, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => this.update_dirty(cx),
                InputEvent::Focus => cx.emit(DocumentEvent::Activated),
                InputEvent::Blur | InputEvent::PressEnter { .. } => {}
            }),
            // Não há evento de cursor; o editor só avisa que algo mudou.
            cx.observe(&editor, |_, _, cx| cx.notify()),
        ];
        Self { document, editor, saved, dirty: false, _subscriptions: subscriptions }
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    pub fn text(&self, cx: &App) -> SharedString {
        self.editor.read(cx).value()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn name(&self) -> SharedString {
        let path = self.document.path();
        path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned().into()
    }

    /// Linha e coluna do cursor, a partir de 1.
    pub fn cursor(&self, cx: &App) -> (u32, u32) {
        let position = self.editor.read(cx).cursor_position();
        (position.line + 1, position.character + 1)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| editor.focus(window, cx));
    }

    /// Registra que `text` foi gravado. O usuário pode ter digitado mais durante a gravação.
    pub fn mark_saved(&mut self, document: Document, text: SharedString, cx: &mut Context<Self>) {
        self.document = document;
        self.saved = text;
        self.update_dirty(cx);
    }

    /// Descarta o texto em edição e mostra o que está no disco.
    pub fn replace(
        &mut self,
        document: Document,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = SharedString::from(text);
        self.editor.update(cx, |editor, cx| editor.set_value(text.clone(), window, cx));
        self.mark_saved(document, text, cx);
    }

    fn update_dirty(&mut self, cx: &mut Context<Self>) {
        let rope = self.editor.read(cx).text();
        self.dirty = rope.len() != self.saved.len() || *rope != *self.saved;
        cx.notify();
    }
}

fn language_of(document: &Document) -> &'static str {
    match document.path().extension().and_then(OsStr::to_str) {
        Some("cs" | "csx") => "csharp",
        Some("json") => "json",
        _ => "text",
    }
}

impl BasePanel for DocumentPanel {
    fn panel_name(&self) -> &'static str {
        "document"
    }

    /// O dock fecha sem perguntar. Aqui quem fecha é o botão do título, que passa pela confirmação.
    fn closable(&self, _: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        if active {
            cx.emit(DocumentEvent::Activated);
        }
    }
}

impl Panel for DocumentPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.name();
        h_flex()
            .gap_1p5()
            .child(name.clone())
            .when(self.dirty, |title| {
                title.child(div().size(px(7.)).rounded_full().bg(cx.theme().primary))
            })
            .child(
                // Sem isto, o clique no botão também seleciona ou arrasta a aba.
                div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                    Button::new("close")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AppIcon::Dismiss).size(px(10.)))
                        .tooltip("Fechar (Ctrl+W)")
                        .accessibility_label(match self.dirty {
                            true => format!("Fechar {name}, com alterações não salvas"),
                            false => format!("Fechar {name}"),
                        })
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(DocumentEvent::CloseRequested);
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

impl Focusable for DocumentPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for DocumentPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            // Sem isto, o editor usaria a borda dos campos, forte demais para um painel.
            Editor::new(&self.editor).h_full().border_color(cx.theme().border),
        )
    }
}
