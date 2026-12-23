//! Small charts of what a program uses over time.

use gpui_kit::{
    Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, PathBuilder, Pixels,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, canvas,
    component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex},
    div, fill, point, px, size,
};

use crate::theme::ui;

/// A chart with its title, its last value and the marks of what happened.
pub(super) struct Chart {
    pub id: &'static str,
    pub title: &'static str,
    pub value: SharedString,
    /// The moments, in seconds, and the values.
    pub points: Vec<(f64, f64)>,
    /// The value at the top.
    pub top: f64,
    /// The seconds from side to side.
    pub range: (f64, f64),
    pub color: Hsla,
    /// Whether the area below the line is painted too.
    pub is_area: bool,
    pub marks: Vec<(f64, Hsla)>,
}

impl Chart {
    pub fn render<T>(self, cx: &Context<T>) -> impl IntoElement + use<T> {
        let (border, muted) = (cx.theme().border, cx.theme().muted_foreground);
        let label = format!("{}: {}", self.title, self.value);
        let top = SharedString::from(format!("{:.0}", self.top));
        v_flex()
            .id(self.id)
            .aria_label(label)
            .w_full()
            .flex_none()
            .child(
                h_flex()
                    .py_1()
                    .child(div().flex_1().font_semibold().child(self.title))
                    .child(self.value.clone()),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(ui(84.))
                    .border_1()
                    .border_color(border)
                    .child(self.drawing(border))
                    .child(
                        div().absolute().top_0().right_1().text_xs().text_color(muted).child(top),
                    ),
            )
            .test_support()
    }

    fn drawing(self, grid: Hsla) -> impl IntoElement {
        let paint = move |bounds: gpui_kit::Bounds<Pixels>, window: &mut gpui_kit::Window| {
            let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let span = (self.range.1 - self.range.0).max(1.);
            let x = |at: f64| ((at - self.range.0) / span) as f32 * width;
            let place = |at: f64, value: f64| {
                let share = (value / self.top.max(f64::EPSILON)).clamp(0., 1.) as f32;
                bounds.origin + point(px(x(at)), px((1. - share) * (height - 2.) + 1.))
            };
            let bar = |left: f32, top: f32, size: gpui_kit::Size<Pixels>| {
                gpui_kit::Bounds::new(bounds.origin + point(px(left), px(top)), size)
            };
            let half = bar(0., height / 2., size(px(width), px(1.)));
            window.paint_quad(fill(half, grid.opacity(0.6)));
            for (at, color) in &self.marks {
                window.paint_quad(fill(bar(x(*at), 0., size(px(1.5), px(height))), *color));
            }
            let (Some(first), Some(last)) = (self.points.first(), self.points.last()) else {
                return;
            };
            if self.is_area {
                let mut area = PathBuilder::fill();
                area.move_to(place(first.0, 0.));
                self.points.iter().for_each(|(at, value)| area.line_to(place(*at, *value)));
                area.line_to(place(last.0, 0.));
                area.close();
                if let Ok(path) = area.build() {
                    window.paint_path(path, self.color.opacity(0.25));
                }
            }
            let mut line = PathBuilder::stroke(px(1.5));
            line.move_to(place(first.0, first.1));
            self.points.iter().skip(1).for_each(|(at, value)| line.line_to(place(*at, *value)));
            if let Ok(path) = line.build() {
                window.paint_path(path, self.color);
            }
        };
        canvas(|_, _, _| {}, move |bounds, _, window, _| paint(bounds, window)).size_full()
    }
}
