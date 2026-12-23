//! "Janela › Dividir": the same document in two editors, one above the other, each with its own
//! scroll position, with a divider that can be dragged.

use gpui_kit::{
    AppContext as _, Context, Div, DragMoveEvent, Empty, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window,
    component::{
        ActiveTheme as _,
        input::{EditorState, InputEvent},
        v_flex,
    },
    div, relative,
};

use super::{DocumentEvent, DocumentPanel, document::code_editor};
use crate::theme::ui;

/// The smallest share either part keeps, so neither disappears while dragging.
const MIN_RATIO: f32 = 0.1;

pub struct Split {
    pub(super) editor: Entity<EditorState>,
    /// Share of the height above the divider.
    pub(super) ratio: f32,
    _links: [Subscription; 3],
}

/// What is dragged when the divider moves.
#[derive(Clone)]
struct DividerDrag;

impl Render for DividerDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Split {
    pub(super) fn render(
        &self,
        top: &Entity<EditorState>,
        over_top: Div,
        cx: &mut Context<DocumentPanel>,
    ) -> impl IntoElement + use<> {
        let ratio = self.ratio;
        v_flex()
            .id("document-split")
            .flex_1()
            .min_h_0()
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<DividerDrag>, _, cx| {
                let bounds = event.bounds;
                let height = f32::from(bounds.size.height);
                if height > 0. {
                    let y = f32::from(event.event.position.y - bounds.origin.y);
                    this.set_split_ratio(y / height, cx);
                }
            }))
            .child(
                div()
                    .relative()
                    .h(relative(ratio))
                    .min_h_0()
                    .child(code_editor(top, cx))
                    .child(over_top),
            )
            .child(
                div()
                    .id("split-divider")
                    .flex_none()
                    .h(ui(6.))
                    .cursor_row_resize()
                    .bg(cx.theme().tokens.tab_bar)
                    .border_y_1()
                    .border_color(cx.theme().border)
                    .on_drag(DividerDrag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                    // As in Visual Studio, a double click on the divider removes the division.
                    .on_click(cx.listener(|this, event: &gpui_kit::ClickEvent, window, cx| {
                        if event.click_count() == 2 {
                            this.toggle_split(window, cx);
                        }
                    })),
            )
            .child(div().flex_1().min_h_0().child(code_editor(&self.editor, cx)))
    }
}

impl DocumentPanel {
    pub fn is_split(&self) -> bool {
        self.split.is_some()
    }

    /// Share of the height above the divider, when divided.
    pub fn split_ratio(&self) -> Option<f32> {
        self.split.as_ref().map(|split| split.ratio)
    }

    /// Divides the document or removes the division. The new part starts at the same place.
    pub fn toggle_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.split.take() {
            Some(_) => self.focus(window, cx),
            None => self.split_at(0.5, window, cx),
        }
        cx.notify();
    }

    pub fn split_at(&mut self, ratio: f32, window: &mut Window, cx: &mut Context<Self>) {
        let parts = self.view_parts(cx);
        let (editor, links) = DocumentPanel::build_view_editor(parts, window, cx);
        let (selection, scroll) = {
            let top = self.editor().read(cx);
            (top.selected_range(), self.scroll_of_code(cx))
        };
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(selection, cx);
            editor.set_scroll_offset(scroll, cx);
        });
        let focused = cx.subscribe(&editor, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Focus) {
                cx.emit(DocumentEvent::Activated);
            }
        });
        let [a, b] = links;
        self.split = Some(Split { editor, ratio: clamp(ratio), _links: [a, b, focused] });
        cx.notify();
    }

    pub fn set_split_ratio(&mut self, ratio: f32, cx: &mut Context<Self>) {
        if let Some(split) = &mut self.split {
            split.ratio = clamp(ratio);
            cx.notify();
        }
    }
}

fn clamp(ratio: f32) -> f32 {
    match ratio.is_finite() {
        true => ratio.clamp(MIN_RATIO, 1. - MIN_RATIO),
        false => 0.5,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn neither_part_disappears() {
        assert_eq!(super::clamp(0.), super::MIN_RATIO);
        assert_eq!(super::clamp(f32::NAN), 0.5);
        assert_eq!(super::clamp(0.3), 0.3);
    }
}
