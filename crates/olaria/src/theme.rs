//! Olaria's light and dark themes.

use gpui_kit::{
    App, Global, Hsla, Pixels, Rems, Result, Window,
    component::{ActiveTheme as _, Theme, ThemeMode, ThemeRegistry},
    px, rems,
};
use olaria_core::config::settings::{Settings, ThemeChoice};

const THEMES: &str = include_str!("../assets/themes/olaria.json");

/// Registers the themes and makes them the app's light and dark themes.
pub fn install(cx: &mut App) -> Result<()> {
    ThemeRegistry::global_mut(cx).load_themes_from_str(THEMES)?;
    let find = |name: &str, cx: &App| {
        let theme = ThemeRegistry::global(cx).themes().get(name).cloned();
        theme.ok_or_else(|| anyhow::anyhow!("tema ausente: {name}"))
    };
    let (light, dark) = (find("Olaria Claro", cx)?, find("Olaria Escuro", cx)?);
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
    });
    Ok(())
}

pub fn apply(settings: &Settings, window: &mut Window, cx: &mut App) {
    match settings.theme {
        ThemeChoice::System => Theme::sync_system_appearance(Some(window), cx),
        ThemeChoice::Light => Theme::change(ThemeMode::Light, Some(window), cx),
        ThemeChoice::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
    }
    let (smallest, largest) = EDITOR_ZOOM_RANGE;
    cx.set_global(EditorZoom(f32::from(settings.editor_zoom.clamp(smallest, largest)) / 100.));
    // The preferences file may have been edited by hand.
    let scale = f32::from(settings.app_scale.clamp(APP_SCALES[0], APP_SCALES[5])) / 100.;
    Theme::update(cx, |theme| {
        // The kit sizes the whole interface relative to `font_size`.
        theme.font_size = px(BASE_SIZE * scale);
        theme.mono_font_size = px(CODE_SIZE * scale);
    });
    cx.refresh_windows();
}

/// Interface sizes, in percent.
pub const APP_SCALES: [u16; 6] = [80, 90, 100, 110, 130, 150];
/// Code sizes offered in the menu, in percent.
pub const EDITOR_ZOOMS: [u16; 6] = [50, 75, 100, 125, 150, 200];
/// Smallest and largest code size with the mouse wheel.
pub const EDITOR_ZOOM_RANGE: (u16, u16) = (50, 300);

const BASE_SIZE: f32 = 16.;
const CODE_SIZE: f32 = 13.;

struct EditorZoom(f32);

impl Global for EditorZoom {}

/// Code font size, with scale and zoom already applied.
pub fn code_size(cx: &App) -> Pixels {
    cx.theme().mono_font_size * cx.try_global::<EditorZoom>().map_or(1., |zoom| zoom.0)
}

/// An interface measure, in pixels at 100% scale. Grows with it.
pub fn ui(size: f32) -> Rems {
    rems(size / BASE_SIZE)
}

/// Like [`ui`], for things that only accept pixels.
pub fn ui_px(size: f32, cx: &App) -> Pixels {
    cx.theme().font_size * (size / BASE_SIZE)
}

/// Colors with a fixed meaning in the interface. See `specs/02-identidade-visual.md`.
pub struct Accents {
    /// Solution, highlighted project, Olaria.
    pub clay: Hsla,
    /// Folders and warnings.
    pub amber: Hsla,
    /// Save and information.
    pub blue: Hsla,
    /// C# and projects.
    pub teal: Hsla,
    /// Data, such as JSON.
    pub olive: Hsla,
    pub breakpoint: Hsla,
    /// Line where the program stopped.
    pub current_line: Hsla,
}

pub fn accents(cx: &App) -> Accents {
    let theme = cx.theme();
    Accents {
        clay: theme.primary,
        amber: theme.warning,
        blue: theme.info,
        teal: theme.cyan,
        olive: theme.success,
        breakpoint: theme.danger,
        current_line: theme.warning,
    }
}

/// Editor background, also used in "sunken" fields and frames.
pub fn editor_background(cx: &App) -> Hsla {
    cx.theme().highlight_theme.style.editor_background.unwrap_or(cx.theme().background)
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::ThemeSet;
    use serde_json::Value;

    /// Paths of all values in the JSON, like `colors/border`.
    fn keys(value: &Value, prefix: &str, found: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    keys(value, &format!("{prefix}/{key}"), found);
                }
            }
            Value::Array(items) => {
                for (index, value) in items.iter().enumerate() {
                    keys(value, &format!("{prefix}/{index}"), found);
                }
            }
            Value::Null => {}
            _ => found.push(prefix.to_owned()),
        }
    }

    /// The kit ignores keys it does not know, so a typo would go unnoticed.
    #[test]
    fn every_theme_key_is_known_to_the_kit() {
        let source: Value = serde_json::from_str(super::THEMES).unwrap();
        let parsed: ThemeSet = serde_json::from_str(super::THEMES).unwrap();
        let (mut expected, mut known) = (Vec::new(), Vec::new());
        keys(&source, "", &mut expected);
        keys(&serde_json::to_value(parsed).unwrap(), "", &mut known);
        let unknown: Vec<_> = expected.iter().filter(|key| !known.contains(key)).collect();
        assert!(unknown.is_empty(), "chaves ignoradas: {unknown:?}");
    }
}
