//! Screens. They show the data they receive and emit events; the `Workspace` accesses the disk.

pub mod arrangement;
pub mod branch_picker;
pub mod cleanup_profiles;
pub mod clone;
pub mod columns;
pub mod config_manager;
pub mod connection;
pub mod editor;
pub mod editorconfig;
pub mod git_repository;
pub mod git_settings;
pub mod go_to_all;
pub mod go_to_line;
pub mod menu_bar;
pub mod new_item;
pub mod new_project;
pub mod project_properties;
pub mod pull_requests;
pub mod reference_manager;
pub mod responsive;
pub mod start;
pub mod startup_projects;

use std::path::Path;

use gpui_kit::{
    App, IntoElement, ParentElement as _, Styled as _, canvas, component::ActiveTheme as _, div,
    fill, point, px, size,
};

use crate::theme::ui;

/// The Olaria pot, drawn with the theme colors.
pub fn logo(side: f32, cx: &App) -> impl IntoElement {
    let (clay, stripe) = (cx.theme().primary, cx.theme().primary_foreground);
    div().flex_none().size(ui(side)).child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let unit = f32::from(bounds.size.width) / 20.;
                let at = |x: f32, y: f32| bounds.origin + point(px(x * unit), px(y * unit));
                let mut pot = gpui_kit::PathBuilder::fill();
                pot.move_to(at(6., 2.));
                pot.line_to(at(14., 2.));
                pot.line_to(at(14., 3.6));
                pot.cubic_bezier_to(at(17.5, 11.), at(14., 5.1), at(17.5, 6.8));
                pot.cubic_bezier_to(at(12.5, 18.), at(17.5, 15.), at(14.9, 18.));
                pot.line_to(at(7.5, 18.));
                pot.cubic_bezier_to(at(2.5, 11.), at(5.1, 18.), at(2.5, 15.));
                pot.cubic_bezier_to(at(6., 3.6), at(2.5, 6.8), at(6., 5.1));
                pot.close();
                if let Ok(path) = pot.build() {
                    window.paint_path(path, clay);
                }
                for y in [8.9, 11.9] {
                    let bar = size(px(14. * unit), px(1.2 * unit));
                    window.paint_quad(fill(gpui_kit::Bounds::new(at(3., y), bar), stripe));
                }
            },
        )
        .size_full(),
    )
}

/// Path for reading, with `~` in place of the home folder.
pub fn display_path(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_path_shortens_only_the_home_folder() {
        let home = Path::new("/home/ana");
        assert_eq!(display_path(Path::new("/home/ana/x/y"), home), "~/x/y");
        assert_eq!(display_path(home, home), "~");
        assert_eq!(display_path(Path::new("/home/anabela"), home), "/home/anabela");
    }
}
