//! Olaria's interface, in GPUI.

pub mod actions;
pub mod assets;
pub mod debugger;
pub mod dialogs;
pub mod language;
pub mod menus;
pub mod theme;
pub mod views;
pub mod workspace;

use gpui_kit::{App, Result};

/// Sets up the kit, fonts, themes and shortcuts. Must come before opening windows.
pub fn init(cx: &mut App) -> Result<()> {
    gpui_kit::init(cx);
    gpui_kit::component::set_locale("pt-BR");
    assets::load_fonts(cx)?;
    theme::install(cx)?;
    actions::bind_keys(cx);
    Ok(())
}
