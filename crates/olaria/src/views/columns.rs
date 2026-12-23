//! Columns of a table that the user can resize, and that give way when there is no room.

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    App, AppContext as _, ClickEvent, Context, Div, Empty, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, Render, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, component::ActiveTheme as _, div, prelude::FluentBuilder as _, px,
};

use super::arrangement;
use crate::theme::{ui, ui_px};

const WIDEST: f32 = 600.;

/// A column with its own width. The main one, which takes what is left, is not one of these.
#[derive(Debug, Clone, Copy)]
pub struct Column {
    /// Keeps the width between runs.
    pub name: &'static str,
    pub title: &'static str,
    pub width: f32,
    /// How far it shrinks before it leaves.
    pub min: f32,
    /// The lowest leaves first. `None` never leaves.
    pub rank: Option<u8>,
    /// It is before the main column, so its divider is on its right.
    pub leads: bool,
}

impl Column {
    /// One after the main column, which leaves in the order of `rank`.
    pub const fn new(
        name: &'static str,
        title: &'static str,
        width: f32,
        min: f32,
        rank: u8,
    ) -> Self {
        Self { name, title, width, min, rank: Some(rank), leads: false }
    }
}

/// The width of each column, or `None` for the ones with no room, and what is left for the main
/// column.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit<const N: usize> {
    pub widths: [Option<f32>; N],
    pub main: f32,
}

/// Fits `columns` in `room`, leaving at least `main` for the main column: first they shrink, then
/// they leave, one at a time.
fn fit<const N: usize>(
    columns: &[Column; N],
    wanted: [f32; N],
    room: f32,
    gap: f32,
    main: f32,
) -> Fit<N> {
    let mut widths = wanted.map(Some);
    let left = |widths: &[Option<f32>; N]| {
        room - widths.iter().flatten().map(|width| width + gap).sum::<f32>()
    };
    let mut order: Vec<usize> = (0..N).collect();
    order.sort_by_key(|ix| columns[*ix].rank.unwrap_or(u8::MAX));
    for ix in &order {
        let missing = main - left(&widths);
        if missing <= 0. {
            break;
        }
        widths[*ix] = Some((wanted[*ix] - missing).max(columns[*ix].min.min(wanted[*ix])));
    }
    for ix in order {
        if main <= left(&widths) {
            break;
        }
        if columns[ix].rank.is_some() {
            widths[ix] = None;
        }
    }
    Fit { main: left(&widths).max(0.), widths }
}

/// The widths for a table with this `room`, all at 100% scale.
pub fn fit_columns<const N: usize>(
    columns: &[Column; N],
    room: Pixels,
    gap: f32,
    main: f32,
    cx: &App,
) -> Fit<N> {
    let wanted = columns.map(|column| arrangement::size(column.name, column.width, cx));
    fit(columns, wanted, room / ui_px(1., cx), gap, main)
}

struct ColumnDrag {
    name: &'static str,
    width: f32,
    /// Where the pointer was when the drag started.
    from: Rc<Cell<Pixels>>,
}

struct Nothing;

impl Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// The title of a column, with the divider that changes its width. A double click on the divider
/// gives the usual width back.
pub fn column_title(column: &Column, width: f32, title: impl IntoElement, cx: &App) -> Div {
    let Column { name, min, leads, .. } = *column;
    let drag = ColumnDrag { name, width, from: Rc::default() };
    let line = cx.theme().border;
    let divider = div()
        .id(name)
        .aria_label(format!("Largura da coluna {}", column.title))
        .absolute()
        .top_0()
        .bottom_0()
        .w(ui(9.))
        .map(|divider| match leads {
            true => divider.right(-ui(9.)),
            false => divider.left(-ui(9.)),
        })
        .flex()
        .justify_center()
        .cursor_col_resize()
        .child(div().h_full().w(px(1.)).bg(line))
        .hover(|divider| divider.bg(line.opacity(0.5)))
        // Not a click on the title, which may sort the table.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_drag(drag, |drag, _, window, cx| {
            drag.from.set(window.mouse_position().x);
            cx.new(|_| Nothing)
        })
        .on_drag_move::<ColumnDrag>(move |event, window, cx| {
            let drag = event.drag(cx);
            if drag.name != name {
                return;
            }
            let moved = (event.event.position.x - drag.from.get()) / ui_px(1., cx);
            let width = if leads { drag.width + moved } else { drag.width - moved };
            arrangement::set_size(name, Some(width.clamp(min, WIDEST)), cx);
            window.refresh();
        })
        .on_click(move |event: &ClickEvent, window, cx| {
            if event.click_count() == 2 {
                arrangement::set_size(name, None, cx);
                window.refresh();
            }
        })
        .test_support();
    div()
        .relative()
        .flex_none()
        .h_full()
        .flex()
        .items_center()
        .w(ui(width))
        .child(title)
        .child(divider)
}

/// The room of a column in a row, under its title.
pub fn column_cell(width: f32) -> Div {
    div().flex_none().w(ui(width)).truncate()
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn column(width: f32, min: f32, rank: Option<u8>) -> Column {
        Column { name: "", title: "", width, min, rank, leads: false }
    }

    const COLUMNS: [Column; 3] =
        [column(100., 40., None), column(130., 70., Some(2)), column(60., 60., Some(1))];

    fn widths(room: f32) -> [Option<f32>; 3] {
        fit(&COLUMNS, COLUMNS.map(|it| it.width), room, 10., 200.).widths
    }

    #[test]
    fn columns_shrink_and_then_leave() {
        assert_eq!(widths(600.), [Some(100.), Some(130.), Some(60.)]);
        // 290 + 30 of gaps + 200 of the main one = 520.
        assert_eq!(widths(490.), [Some(100.), Some(100.), Some(60.)]);
        assert_eq!(widths(440.), [Some(80.), Some(70.), Some(60.)]);
        assert_eq!(widths(390.), [Some(40.), Some(70.), None]);
        assert_eq!(widths(300.), [Some(40.), None, None]);
        assert_eq!(widths(100.), [Some(40.), None, None]);
    }

    #[test]
    fn the_main_column_gets_what_is_left() {
        let fitted = fit(&COLUMNS, COLUMNS.map(|it| it.width), 600., 10., 200.);
        assert_eq!(fitted.main, 280.);
        // One the user made thinner than usual does not grow back to its minimum.
        let fitted = fit(&COLUMNS, [30., 130., 60.], 400., 10., 200.);
        assert_eq!(fitted.widths[0], Some(30.));
    }
}
