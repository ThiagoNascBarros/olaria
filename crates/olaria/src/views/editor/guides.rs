//! What is drawn over the code: column guides and the `↵` of wrapped lines (OLARIA-038).
//!
//! The kit has neither, so they are painted on top of the editor, with the positions it reports
//! from its last layout. The guides are thin and translucent, so the text stays readable.

use gpui_kit::{
    App, Bounds, Pixels, SharedString, TextAlign, TextRun, Window,
    component::{
        ActiveTheme as _,
        input::{EditorState, RopeExt as _},
    },
    fill, font, point, px, size,
};

use crate::theme::{code_size, editor_colors};

/// Where a column guide goes, from the left of column 0 of the text.
pub fn guide_x(column_zero: Pixels, char_width: Pixels, column: usize) -> Pixels {
    column_zero + char_width * column as f32
}

/// The column under a point, rounded to the nearest edge between characters.
pub fn column_at(column_zero: Pixels, char_width: Pixels, x: Pixels) -> Option<usize> {
    if char_width <= px(0.) || x < column_zero {
        return None;
    }
    Some(((x - column_zero) / char_width).round() as usize)
}

/// Width of one character of the code font, at the current size.
pub fn char_width(window: &Window, cx: &App) -> Pixels {
    let font_id = window.text_system().resolve_font(&font(cx.theme().mono_font_family.clone()));
    window.text_system().em_advance(font_id, code_size(cx)).unwrap_or(px(8.))
}

/// The left of column 0 of the text, with the horizontal scroll, in window coordinates.
pub fn column_zero(editor: &EditorState) -> Option<Pixels> {
    let visible = editor.visible_row_range()?;
    let start = editor.text().line_start_offset(visible.start);
    Some(editor.range_to_bounds(&(start..start))?.left())
}

/// What to draw over the code, measured from the editor's last layout.
#[derive(Debug, Default)]
pub struct Overlay {
    guides: Vec<Bounds<Pixels>>,
    /// Top left of each `↵`, with the height of its row.
    glyphs: Vec<(gpui_kit::Point<Pixels>, Pixels)>,
}

pub fn measure(
    editor: &EditorState,
    guides: &[usize],
    wrap_glyphs: bool,
    width: Pixels,
) -> Overlay {
    let mut overlay = Overlay::default();
    let Some(zero) = column_zero(editor) else { return overlay };
    let area = editor.input_bounds();
    // The guides do not go over the line numbers when the code scrolls sideways.
    let text_left = area.left() + editor.text_origin_offset().unwrap_or_default();
    for &column in guides {
        let x = guide_x(zero, width, column);
        if x >= text_left && x < area.right() {
            overlay.guides.push(Bounds::new(point(x, area.top()), size(px(1.), area.size.height)));
        }
    }
    if wrap_glyphs && let Some(visible) = editor.visible_row_range() {
        // A discreet `↵` after each part of a line that continues below, like Visual Studio.
        let (text, map) = (editor.text(), editor.display_map());
        for line in visible {
            let Some(rows) = map.buffer_line_to_display_row_range(line) else { continue };
            for row in rows.start..rows.end.saturating_sub(1) {
                let next = map.display_row_column_to_offset(row + 1, 0);
                let Some(chars) = text.byte_to_char_idx(next).checked_sub(1) else { continue };
                let last = text.char_to_byte_idx(chars);
                let Some(bounds) = editor.range_to_bounds(&(last..last)) else { continue };
                let origin = point(bounds.left() + width + px(2.), bounds.top());
                overlay.glyphs.push((origin, bounds.size.height));
            }
        }
    }
    overlay
}

pub fn paint(overlay: &Overlay, window: &mut Window, cx: &mut App) {
    let colors = editor_colors(cx);
    for line in &overlay.guides {
        window.paint_quad(fill(*line, colors.guide));
    }
    if overlay.glyphs.is_empty() {
        return;
    }
    let run = TextRun {
        len: "↵".len(),
        font: font(cx.theme().mono_font_family.clone()),
        color: colors.wrap_glyph,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let glyph =
        window.text_system().shape_line(SharedString::from("↵"), code_size(cx), &[run], None);
    for (origin, height) in &overlay.glyphs {
        glyph.paint(*origin, *height, TextAlign::Left, None, window, cx).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guides_and_clicks_agree_on_the_column() {
        let (zero, width) = (px(40.), px(8.));
        assert_eq!(guide_x(zero, width, 80), px(680.));
        assert_eq!(column_at(zero, width, px(681.)), Some(80));
        assert_eq!(column_at(zero, width, px(677.)), Some(80));
        assert_eq!(column_at(zero, width, px(30.)), None);
    }
}
