//! "Janela › Nova Janela": another tab of an open document, like `Pedido.cs:2`.
//!
//! The document itself (its file, unsaved state, saving and C# support) stays with the
//! `DocumentPanel`; this tab only has its own editor, linked to the document's.

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window,
    component::{
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        input::{EditorState, InputEvent},
        v_flex,
    },
    div,
};
use olaria_core::editing::tab_order::view_title;

use super::{DocumentPanel, document::code_editor};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewEvent {
    Activated,
    /// The dock brought the tab to the front of its group.
    Shown,
}

pub struct DocumentViewPanel {
    source: Entity<DocumentPanel>,
    editor: Entity<EditorState>,
    /// 2 for the first "Nova Janela", 3 for the next…
    number: u8,
    pub(super) pinned: bool,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<ViewEvent> for DocumentViewPanel {}
impl EventEmitter<PanelEvent> for DocumentViewPanel {}

impl DocumentViewPanel {
    pub fn new(
        source: Entity<DocumentPanel>,
        number: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (editor, [a, b]) = DocumentPanel::new_view_editor(&source, window, cx);
        // Starts where the document is.
        let (selection, scroll) = {
            let shown = source.read(cx);
            (shown.editor().read(cx).selected_range(), shown.scroll_of_code(cx))
        };
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(selection, cx);
            editor.set_scroll_offset(scroll, cx);
        });
        let subscriptions = [
            a,
            b,
            cx.subscribe(&editor, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Focus) {
                    cx.emit(ViewEvent::Activated);
                }
            }),
            // Name, dirty mark and number follow the document.
            cx.observe(&source, |_, _, cx| cx.notify()),
        ];
        Self { source, editor, number, pinned: false, _subscriptions: subscriptions }
    }

    pub fn source(&self) -> &Entity<DocumentPanel> {
        &self.source
    }

    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    pub fn number(&self) -> u8 {
        self.number
    }

    pub fn title(&self, cx: &App) -> SharedString {
        let source = self.source.read(cx);
        view_title(&source.name(), self.number, source.tab().views).into()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| editor.focus(window, cx));
    }
}

impl BasePanel for DocumentViewPanel {
    fn panel_name(&self) -> &'static str {
        "document-view"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        if active {
            cx.emit(ViewEvent::Shown);
        }
    }
}

impl Panel for DocumentViewPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        DocumentViewPanel::title(self, cx)
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for DocumentViewPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for DocumentViewPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().size_full().child(div().flex_1().min_h_0().child(code_editor(&self.editor, cx)))
    }
}
