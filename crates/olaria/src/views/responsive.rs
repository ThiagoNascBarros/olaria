//! How the screens adapt to the room they have, which is not the size of the window: a tool window
//! may be docked, among the documents or floating.

use gpui_kit::{App, Pixels};

use crate::theme::ui_px;

/// The classes of width that Microsoft uses for its apps, at 100% scale.
/// See <https://learn.microsoft.com/windows/apps/design/layout/screen-sizes-and-breakpoints-for-responsive-design>.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WidthClass {
    /// Up to 640: one thing at a time.
    Compact,
    /// Up to 1007: two side by side.
    Medium,
    /// Everything side by side.
    Large,
}

impl WidthClass {
    pub fn of(width: Pixels, cx: &App) -> Self {
        Self::at_scale(width / ui_px(1., cx))
    }

    fn at_scale(width: f32) -> Self {
        match width {
            ..641. => Self::Compact,
            ..1008. => Self::Medium,
            _ => Self::Large,
        }
    }
}

/// A name cut at the end so that a label keeps its place.
pub fn shorten(name: &str, letters: usize) -> String {
    match name.char_indices().nth(letters) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_change_class_at_the_breakpoints() {
        let classes = [320., 640., 641., 1007., 1008., 2000.].map(WidthClass::at_scale);
        use WidthClass::*;
        assert_eq!(classes, [Compact, Compact, Medium, Medium, Large, Large]);
    }

    #[test]
    fn long_names_are_cut_between_letters() {
        assert_eq!(shorten("main", 4), "main");
        assert_eq!(shorten("correção-do-frete", 7), "correçã…");
    }
}
