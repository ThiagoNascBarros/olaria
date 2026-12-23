//! Parts that the windows with a table share.

use gpui_kit::{
    AppContext as _, Context, Div, Entity, IntoElement, ParentElement as _, SharedString,
    Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Sizable as _, h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
};

use crate::theme::ui;

/// A search field that draws the window again at each letter.
pub(super) fn search_field<T: 'static>(
    window: &mut Window,
    cx: &mut Context<T>,
) -> (Entity<InputState>, Subscription) {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("Buscar"));
    let typing = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    });
    (search, typing)
}

/// The bar at the top, with the search field.
pub(super) fn search_bar<T>(
    search: &Entity<InputState>,
    id: &'static str,
    label: &'static str,
    cx: &Context<T>,
) -> Div {
    let field = Input::new(search).id(id).xsmall().aria_label(label);
    h_flex()
        .flex_none()
        .px_2()
        .py_1()
        .gap_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(div().w(ui(220.)).child(field))
}

/// A line with no cells: the header and the rows share it.
pub(super) fn line(height: f32) -> Div {
    h_flex().w_full().flex_none().h(ui(height)).gap_2()
}

pub(super) fn cell(width: f32, text: SharedString) -> Div {
    div().w(ui(width)).flex_none().truncate().child(text)
}

/// The cell that takes the room that is left.
pub(super) fn wide_cell(text: SharedString) -> Div {
    div().flex_1().min_w_0().truncate().child(text)
}

/// The whole window: the bar, the titles and the rows, or why there is none.
pub(super) fn table<T>(
    bar: Div,
    titles: Div,
    rows: Vec<impl IntoElement>,
    empty: Option<&'static str>,
    cx: &Context<T>,
) -> Div {
    let (border, muted) = (cx.theme().border, cx.theme().muted_foreground);
    v_flex()
        .size_full()
        .child(bar)
        .child(titles.border_b_1().border_color(border).text_color(muted))
        .children(empty.map(|text| div().px_3().py_2().text_color(muted).child(text)))
        .child(v_flex().flex_1().min_h_0().overflow_y_scrollbar().children(rows))
}

/// The panel of a tab with a fixed title and nothing around its content.
macro_rules! tab_panel {
    ($panel:ty, $name:literal, $title:literal) => {
        impl gpui_kit::component::dock::BasePanel for $panel {
            fn panel_name(&self) -> &'static str {
                $name
            }
        }

        impl gpui_kit::component::dock::Panel for $panel {
            fn tab_name(&self, _: &gpui_kit::App) -> Option<gpui_kit::SharedString> {
                Some($title.into())
            }

            fn title(
                &mut self,
                _: &mut gpui_kit::Window,
                _: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                $title
            }

            fn zoom_control(
                &self,
                _: &gpui_kit::App,
            ) -> Option<gpui_kit::component::dock::PanelControl> {
                None
            }

            fn inner_padding(&self, _: &gpui_kit::App) -> bool {
                false
            }
        }
    };
}
pub(super) use tab_panel;
