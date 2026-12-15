//! Interface da Olaria, em GPUI.

pub mod actions;
pub mod assets;
pub mod debugger;
pub mod dialogs;
pub mod language;
pub mod theme;
pub mod views;
pub mod workspace;

use gpui_kit::{App, Result};

/// Prepara o kit, as fontes, os temas e os atalhos. Precisa vir antes de abrir janelas.
pub fn init(cx: &mut App) -> Result<()> {
    gpui_kit::init(cx);
    gpui_kit::component::set_locale("pt-BR");
    assets::load_fonts(cx)?;
    theme::install(cx)?;
    actions::bind_keys(cx);
    actions::set_menus(false, cx);
    Ok(())
}
