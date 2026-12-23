//! Olaria's light and dark themes.

use gpui_kit::{
    App, Global, Hsla, Pixels, Rems, Result, Window,
    component::{ActiveTheme as _, Theme, ThemeMode, ThemeRegistry},
    px, rems,
};
use olaria_core::{
    config::settings::{Settings, ThemeChoice},
    language::semantic::TokenClass,
};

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

/// Colors of the editor's visual aids (OLARIA-038).
///
/// They live here and not in `olaria.json` because the kit's theme has no keys for them and drops
/// the ones it does not know.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditorColors {
    /// Bracket pairs by level, repeating every three: gold, orchid and blue, like Visual Studio.
    pub brackets: [Hsla; 3],
    /// Background of the pair next to the cursor.
    pub bracket_match: Hsla,
    /// Wavy line under a delimiter without a partner.
    pub orphan: Hsla,
    /// Background of the occurrences of the symbol under the cursor.
    pub reference: Hsla,
    /// The same, where the symbol is written.
    pub reference_write: Hsla,
    pub guide: Hsla,
    /// Spaces at the end of the line.
    pub trailing: Hsla,
    /// The `↵` mark of wrapped lines.
    pub wrap_glyph: Hsla,
    /// Marks on the scrollbar (OLARIA-035).
    pub overview: OverviewColors,
    /// Changes since the staged version, in the margin (OLARIA-058).
    pub changes: ChangeColors,
    /// Blocks of the map: keyword, type, comment, string, number and other text.
    pub minimap: [Hsla; 6],
}

/// Bars in the margin, as in Visual Studio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChangeColors {
    pub added: Hsla,
    pub modified: Hsla,
    pub deleted: Hsla,
}

/// Colors of the marks on the scrollbar, as in Visual Studio's enhanced scrollbar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverviewColors {
    pub unsaved: Hsla,
    pub git: Hsla,
    pub error: Hsla,
    pub warning: Hsla,
    pub info: Hsla,
    pub breakpoint: Hsla,
    /// Bookmarks (OLARIA-037), the blue of Visual Studio's.
    pub bookmark: Hsla,
    pub cursor: Hsla,
    /// The area of the code on screen, over the map.
    pub visible: Hsla,
}

/// Colors of the lines of the commit graph (OLARIA-056), told apart in both themes.
const LANES: [[u32; 2]; 8] = [
    [0xAD4E2BFF, 0xE0896FFF],
    [0x1E7A94FF, 0x5CB8D1FF],
    [0x5F7A1EFF, 0xA8C256FF],
    [0x8B4BA8FF, 0xC792E0FF],
    [0x9A6A00FF, 0xE0B04AFF],
    [0x0B5CADFF, 0x6FA8EBFF],
    [0xA8326BFF, 0xE883B0FF],
    [0x1F7A5CFF, 0x5CC9A0FF],
];

/// The color of a line of the graph; they repeat when there are more lines than colors.
pub fn lane_color(lane: usize, dark: bool) -> Hsla {
    hex(LANES[lane % LANES.len()][usize::from(dark)])
}

fn hex(value: u32) -> Hsla {
    gpui_kit::rgba(value).into()
}

pub fn editor_colors(cx: &App) -> EditorColors {
    editor_colors_for(cx.theme().mode.is_dark())
}

pub(crate) fn editor_colors_for(dark: bool) -> EditorColors {
    match dark {
        true => EditorColors {
            brackets: [hex(0xFFD700FF), hex(0xDA70D6FF), hex(0x179FFFFF)],
            bracket_match: hex(0x6A6964A0),
            orphan: hex(0xF0605AFF),
            reference: hex(0x4A494570),
            reference_write: hex(0x6A6964B0),
            guide: hex(0x4A4945FF),
            trailing: hex(0xF0605A40),
            wrap_glyph: hex(0x75726AFF),
            changes: ChangeColors {
                added: hex(0x6CC26EFF),
                modified: hex(0x4A90D9FF),
                deleted: hex(0xF0605AFF),
            },
            overview: OverviewColors {
                unsaved: hex(0xE5C07BFF),
                git: hex(0x4A90D9FF),
                error: hex(0xF0605AFF),
                warning: hex(0xA8B545FF),
                info: hex(0x8C8A84FF),
                breakpoint: hex(0xE51400FF),
                bookmark: hex(0x3794FFFF),
                cursor: hex(0x6F9FE0FF),
                visible: hex(0xFFFFFF1C),
            },
            minimap: [
                hex(0xE0896FFF),
                hex(0x4EC9B0FF),
                hex(0x7A9A60FF),
                hex(0xD69D85FF),
                hex(0xB5CEA8FF),
                hex(0xA9A59BFF),
            ],
        },
        false => EditorColors {
            brackets: [hex(0x8F6A00FF), hex(0xA0339BFF), hex(0x0B66BFFF)],
            bracket_match: hex(0xC9C5B6C0),
            orphan: hex(0xB3261EFF),
            reference: hex(0xD8D4C680),
            reference_write: hex(0xC0BBA8C0),
            guide: hex(0xD1CEC1FF),
            trailing: hex(0xB3261E30),
            wrap_glyph: hex(0x9A968AFF),
            changes: ChangeColors {
                added: hex(0x2E8B3DFF),
                modified: hex(0x0B66BFFF),
                deleted: hex(0xC50F1FFF),
            },
            overview: OverviewColors {
                unsaved: hex(0xD4A017FF),
                git: hex(0x0B66BFFF),
                error: hex(0xB3261EFF),
                warning: hex(0x7C8A1EFF),
                info: hex(0x8A867CFF),
                breakpoint: hex(0xC50F1FFF),
                bookmark: hex(0x0F6CBDFF),
                cursor: hex(0x1E4F8AFF),
                visible: hex(0x0000001A),
            },
            minimap: [
                hex(0xB0402AFF),
                hex(0x1F7A6DFF),
                hex(0x8A9A7AFF),
                hex(0xA0522DFF),
                hex(0x8F6A00FF),
                hex(0x5C5A54FF),
            ],
        },
    }
}

pub fn is_dark(cx: &App) -> bool {
    cx.theme().mode.is_dark()
}

/// Color of a name in C# by what it is, copied from "Visual Studio Claro" and "Escuro".
///
/// The ones that are not names follow the syntax colors of `olaria.json`.
pub fn semantic_color(class: TokenClass, dark: bool) -> Hsla {
    use TokenClass::*;
    let color = match (class, dark) {
        (Class | Delegate, true) => 0x4EC9B0FF,
        (Struct, true) => 0x86C691FF,
        (Interface | Enum | TypeParameter, true) => 0xB8D7A3FF,
        (Class | Delegate | Struct | Interface | Enum | TypeParameter, false) => 0x2B91AFFF,
        (Method, true) => 0xDCDCAAFF,
        (Method, false) => 0x74531FFF,
        (Parameter | Local, true) => 0x9CDCFEFF,
        (Parameter | Local, false) => 0x1F377FFF,
        (StringEscape, true) => 0xFFD68FFF,
        (StringEscape, false) => 0x9A4FE0FF,
        (Excluded, _) => 0x808080FF,
        (Keyword | Tag | Directive, true) => 0xE58E6FFF,
        (Keyword | Tag | Directive, false) => 0xA8482AFF,
        (String, true) => 0xB3C27AFF,
        (String, false) => 0x556318FF,
        (Number, true) => 0xD6A36AFF,
        (Number, false) => 0x8F4E12FF,
        (Comment, true) => 0x8F8C82FF,
        (Comment, false) => 0x716E64FF,
        (Punctuation, true) => 0xB0AEA5FF,
        (Punctuation, false) => 0x5F5D55FF,
        (Attribute, true) => 0x86C5B0FF,
        (Attribute, false) => 0x1F6F5CFF,
        // Visual Studio sets components apart from the tags of HTML with this purple.
        (Component | ComponentAttribute, true) => 0xC9A0F2FF,
        (Component | ComponentAttribute, false) => 0x7A35B8FF,
        (Namespace | Property | Field | Event | EnumMember | Constant, true) => 0xDCDCDCFF,
        (Namespace | Property | Field | Event | EnumMember | Constant, false) => 0x1F1E1DFF,
    };
    hex(color)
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

    /// Contrast of a color against a background, as in WCAG.
    fn contrast(color: gpui_kit::Hsla, background: gpui_kit::Hsla) -> f32 {
        let luminance = |color: gpui_kit::Hsla| {
            let rgb = color.to_rgb();
            let channel = |c: f32| match c <= 0.03928 {
                true => c / 12.92,
                false => ((c + 0.055) / 1.055).powf(2.4),
            };
            0.2126 * channel(rgb.r) + 0.7152 * channel(rgb.g) + 0.0722 * channel(rgb.b)
        };
        let (a, b) = (luminance(color), luminance(background));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn bracket_colors_stand_out_in_both_themes() {
        // Editor backgrounds of `olaria.json`.
        for (dark, background) in [(false, 0xFAF9F5FF), (true, 0x1F1E1DFF)] {
            let background = super::hex(background);
            for color in super::editor_colors_for(dark).brackets {
                let ratio = contrast(color, background);
                assert!(ratio >= 3., "contraste {ratio:.2} abaixo de 3:1 (escuro: {dark})");
            }
        }
    }

    #[test]
    fn graph_lines_stand_out_in_both_themes() {
        for (dark, background) in [(false, 0xFAF9F5FF), (true, 0x1F1E1DFF)] {
            for lane in 0..super::LANES.len() {
                assert!(contrast(super::lane_color(lane, dark), super::hex(background)) >= 3.);
            }
        }
        assert_eq!(super::lane_color(0, true), super::lane_color(super::LANES.len(), true));
    }

    #[test]
    fn kinds_of_names_have_different_readable_colors() {
        use olaria_core::language::semantic::TokenClass::*;
        for (dark, background) in [(false, 0xFAF9F5FF), (true, 0x1F1E1DFF)] {
            let colors = [Class, Method, Field, Parameter, Tag, Attribute, String, Component]
                .map(|c| super::semantic_color(c, dark));
            for (ix, color) in colors.iter().enumerate() {
                assert!(!colors[..ix].contains(color), "cor repetida (escuro: {dark})");
                assert!(contrast(*color, super::hex(background)) >= 3.);
            }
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
