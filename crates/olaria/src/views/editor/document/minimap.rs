//! The map mode of the scrollbar (OLARIA-035): a miniature of the code in place of the bar,
//! with the area on screen over it, as Visual Studio's "Usar modo de mapa". A click centers the
//! code on that point, dragging scrolls and the pointer over it shows a preview of the lines.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Hsla, InteractiveElement as _,
    IntoElement as _, MouseButton, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, TestSupportExt as _, Window,
    base::{Scrollbar, ScrollbarHandle as _, input::EditorScrollbarContext},
    canvas,
    component::ActiveTheme as _,
    div, fill, point, px, size,
};
use olaria_core::{
    config::settings::ScrollbarMode,
    editing::minimap::{Span, TokenKind, row_line, spans},
};

use super::DocumentPanel;
use crate::theme::{editor_background, editor_colors, ui_px};

/// Height of a line of code in the map.
const ROW: f32 = 3.;
/// Columns that fill the width of the map; longer lines are cut at its edge.
const MAP_COLUMNS: f32 = 80.;
/// Lines shown in the preview.
const PREVIEW_LINES: usize = 9;
/// Width of the marks lane the kit draws at the right edge, kept clear of the map.
const MARKS_LANE: f32 = 16.;
const REBUILD_DELAY: Duration = Duration::from_millis(150);

/// What the map draws, shared with the renderer the kit calls every frame.
#[derive(Default)]
pub(super) struct MapData {
    spans: Rc<Vec<Vec<Span>>>,
    lines: Rc<Vec<SharedString>>,
    /// Pointer height over the map, from its top, while it is there.
    hover: Cell<Option<f32>>,
    dragging: Cell<bool>,
}

pub(super) struct Minimap {
    data: Rc<RefCell<MapData>>,
    on: bool,
    rebuild: Task<()>,
}

impl Minimap {
    pub(super) fn new() -> Self {
        Self { data: Rc::default(), on: false, rebuild: Task::ready(()) }
    }
}

/// How the map fits: rows drawn, their height and where the area on screen is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub rows: usize,
    pub map_height: f32,
    pub band_top: f32,
    pub band_height: f32,
}

/// Every line gets a row while they fit in `height`; a long file is sampled to fit.
pub fn geometry(lines: usize, height: f32, content: f64, view: f64, scroll: f64) -> Geometry {
    let fit = (height / ROW).floor().max(1.) as usize;
    let rows = lines.min(fit).max(1);
    let map_height = rows as f32 * ROW;
    let content = content.max(view).max(1.);
    let band_top = (scroll / content) as f32 * map_height;
    let band_height = ((view / content) as f32 * map_height).max(8.).min(map_height);
    Geometry { rows, map_height, band_top, band_height }
}

/// Scroll offset that centers the code at `y` of the map.
pub fn scroll_for(y: f32, geometry: &Geometry, content: f64, view: f64) -> f64 {
    let fraction = f64::from((y / geometry.map_height).clamp(0., 1.));
    (fraction * content - view / 2.).clamp(0., (content - view).max(0.))
}

impl DocumentPanel {
    /// Turns the map on or off as the options say, and redoes its blocks after an edit.
    pub(in crate::views::editor) fn sync_minimap(&mut self, cx: &mut Context<Self>) {
        let options = self.visual_options().scrollbar;
        let on = options.mode == ScrollbarMode::Map;
        if on != self.minimap.on || on {
            let renderer = on.then(|| self.minimap_renderer(cx));
            self.editor.update(cx, |editor, cx| {
                editor.set_scrollbar_renderer(renderer);
                cx.notify();
            });
        }
        self.minimap.on = on;
        if on {
            self.schedule_minimap(Duration::ZERO, cx);
        }
    }

    pub(super) fn schedule_minimap(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if !self.minimap.on {
            return;
        }
        let text = self.text(cx);
        let csharp = self.document.path().extension().is_some_and(|extension| extension == "cs");
        self.minimap.rebuild = cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let (blocks, lines) = cx
                .background_spawn(async move {
                    let lines: Vec<SharedString> =
                        text.split('\n').map(|line| SharedString::from(line.to_owned())).collect();
                    (spans(&text, csharp), lines)
                })
                .await;
            this.update(cx, |this, cx| {
                let mut data = this.minimap.data.borrow_mut();
                data.spans = Rc::new(blocks);
                data.lines = Rc::new(lines);
                drop(data);
                this.editor.update(cx, |_, cx| cx.notify());
            })
            .ok();
        });
    }

    pub(super) fn schedule_minimap_after_edit(&mut self, cx: &mut Context<Self>) {
        self.schedule_minimap(REBUILD_DELAY, cx);
    }

    fn minimap_renderer(&self, cx: &App) -> gpui_kit::base::input::EditorScrollbarRenderer {
        let data = self.minimap.data.clone();
        let options = self.visual_options().scrollbar;
        let width = ui_px(options.map_width.pixels(), cx);
        let preview = options.map_preview;
        Rc::new(move |context, window, cx| render_map(&data, &context, width, preview, window, cx))
    }
}

fn render_map(
    data: &Rc<RefCell<MapData>>,
    context: &EditorScrollbarContext,
    width: Pixels,
    preview: bool,
    _: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let viewport = context.viewport_bounds();
    let height = f32::from(viewport.size.height);
    let view = f64::from(height);
    let content = context.content_height_f64();
    let scroll = -context.scroll_y_f64();
    let shared = data.borrow();
    let (blocks, lines) = (shared.spans.clone(), shared.lines.clone());
    let hover = shared.hover.get();
    drop(shared);
    let line_count = blocks.len().max(1);
    let geometry = geometry(line_count, height, content, view, scroll);
    let colors = editor_colors(cx);
    let (background, border) = (editor_background(cx), cx.theme().border);
    let lane = px(MARKS_LANE);

    let paint_blocks = blocks.clone();
    let map = canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let column = (f32::from(bounds.size.width) - 8.) / MAP_COLUMNS;
            let right = bounds.origin.x + bounds.size.width - px(4.);
            for row in 0..geometry.rows {
                let line = row_line(row, geometry.rows, paint_blocks.len());
                let Some(spans) = paint_blocks.get(line) else { continue };
                let y = bounds.origin.y + px(row as f32 * ROW);
                for span in spans {
                    let x = bounds.origin.x + px(4. + span.start as f32 * column);
                    if x >= right {
                        break;
                    }
                    let block_width = px((span.len as f32 * column).max(1.)).min(right - x);
                    let block = size(block_width, px(ROW - 1.));
                    window.paint_quad(fill(
                        Bounds::new(point(x, y), block),
                        block_color(&colors.minimap, span.kind),
                    ));
                }
            }
            let band = Bounds::new(
                point(bounds.origin.x, bounds.origin.y + px(geometry.band_top)),
                size(bounds.size.width, px(geometry.band_height)),
            );
            window.paint_quad(fill(band, colors.overview.visible));
        },
    )
    .size_full();

    let top = viewport.origin.y;
    let scroll_to = {
        let context = context.clone();
        move |y: Pixels, window: &mut Window| {
            let target = scroll_for(f32::from(y - top), &geometry, content, view);
            let offset = context.offset();
            context.set_offset(point(offset.x, px(-(target as f32))));
            window.refresh();
        }
    };
    let (down, moving, up) = (scroll_to.clone(), scroll_to, data.clone());
    let (data_down, data_move, data_hover) = (data.clone(), data.clone(), data.clone());
    let column = div()
        .id("olaria-minimap")
        .aria_label("Mapa do arquivo")
        .test_support()
        .absolute()
        .top_0()
        .right(lane)
        .w(width)
        .h_full()
        .bg(background)
        .border_l_1()
        .border_color(border)
        .cursor_default()
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            data_down.borrow().dragging.set(true);
            down(event.position.y, window);
            cx.stop_propagation();
        })
        .on_mouse_move(move |event, window, _| {
            let data = data_move.borrow();
            if data.dragging.get() && event.pressed_button == Some(MouseButton::Left) {
                moving(event.position.y, window);
            } else {
                data.dragging.set(false);
            }
            data.hover.set(Some(f32::from(event.position.y - top)));
            window.refresh();
        })
        .on_mouse_up(MouseButton::Left, move |_, _, _| up.borrow().dragging.set(false))
        .on_hover(move |hovered, window, _| {
            if !hovered {
                data_hover.borrow().hover.set(None);
                window.refresh();
            }
        })
        .child(map);

    let mut root = div().size_full().relative().child(column);
    if let Some(y) = hover.filter(|_| preview && !lines.is_empty()) {
        root = root.child(render_preview(&lines, y, &geometry, height, width + lane, cx));
    }
    if context.axis() == gpui_kit::base::ScrollbarAxis::Both {
        root = root.child(Scrollbar::horizontal(context));
    }
    root.into_any_element()
}

fn block_color(colors: &[Hsla; 6], kind: TokenKind) -> Hsla {
    colors[match kind {
        TokenKind::Keyword => 0,
        TokenKind::Type => 1,
        TokenKind::Comment => 2,
        TokenKind::String => 3,
        TokenKind::Number => 4,
        TokenKind::Text => 5,
    }]
}

/// The lines around the pointer, enlarged beside the map.
fn render_preview(
    lines: &[SharedString],
    y: f32,
    geometry: &Geometry,
    height: f32,
    right: Pixels,
    cx: &App,
) -> impl gpui_kit::IntoElement + use<> {
    let fraction = (y / geometry.map_height).clamp(0., 1.);
    let center = ((fraction * lines.len() as f32) as usize).min(lines.len() - 1);
    let first = center.saturating_sub(PREVIEW_LINES / 2);
    let shown: Vec<SharedString> = lines.iter().skip(first).take(PREVIEW_LINES).cloned().collect();
    let theme = cx.theme();
    let line_height = 18.;
    let box_height = shown.len() as f32 * line_height + 12.;
    let top = (y - box_height / 2.).clamp(0., (height - box_height).max(0.));
    div()
        .id("olaria-minimap-preview")
        .aria_label(format!("Prévia das linhas {} a {}", first + 1, first + shown.len()))
        .test_support()
        .absolute()
        .top(px(top))
        .right(right + px(6.))
        .w(px(460.))
        .p(px(6.))
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .rounded(px(4.))
        .shadow_md()
        .font_family(theme.mono_font_family.clone())
        .text_size(px(12.))
        .text_color(theme.foreground)
        .overflow_hidden()
        .children(shown.into_iter().enumerate().map(move |(index, line)| {
            div()
                .h(px(line_height))
                .flex()
                .gap(px(8.))
                .whitespace_nowrap()
                .child(
                    div()
                        .w(px(36.))
                        .flex_none()
                        .text_right()
                        .text_color(theme.muted_foreground)
                        .child((first + index + 1).to_string()),
                )
                .child(SharedString::from(line.trim_end_matches('\r').replace('\t', "    ")))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_file_gets_a_row_per_line() {
        let geometry = geometry(100, 800., 2000., 400., 0.);
        assert_eq!((geometry.rows, geometry.map_height), (100, 300.));
        assert_eq!((geometry.band_top, geometry.band_height), (0., 60.));
    }

    #[test]
    fn a_long_file_is_sampled_to_the_height() {
        let geometry = geometry(20_000, 800., 400_000., 400., 200_000.);
        assert_eq!((geometry.rows, geometry.map_height), (266, 798.));
        assert_eq!(geometry.band_top, 399.);
        assert_eq!(geometry.band_height, 8.);
    }

    #[test]
    fn a_click_centers_the_code_there() {
        let geometry = geometry(100, 800., 2000., 400., 0.);
        assert_eq!(scroll_for(150., &geometry, 2000., 400.), 800.);
        assert_eq!(scroll_for(0., &geometry, 2000., 400.), 0.);
        assert_eq!(scroll_for(500., &geometry, 2000., 400.), 1600.);
    }
}
