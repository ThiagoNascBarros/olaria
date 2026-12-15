//! Temas claro e escuro da Olaria.

use gpui_kit::{
    App, Hsla, Result, Window,
    component::{ActiveTheme as _, Theme, ThemeMode, ThemeRegistry},
};
use olaria_core::settings::ThemeChoice;

const THEMES: &str = include_str!("../assets/themes/olaria.json");

/// Registra os temas e faz deles o claro e o escuro do aplicativo.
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

pub fn apply(choice: ThemeChoice, window: &mut Window, cx: &mut App) {
    match choice {
        ThemeChoice::System => Theme::sync_system_appearance(Some(window), cx),
        ThemeChoice::Light => Theme::change(ThemeMode::Light, Some(window), cx),
        ThemeChoice::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
    }
}

/// Cores com significado fixo na interface. Veja `specs/02-identidade-visual.md`.
pub struct Accents {
    /// Solução, projeto em destaque, Olaria.
    pub clay: Hsla,
    /// Pastas e avisos.
    pub amber: Hsla,
    /// Salvar e informação.
    pub blue: Hsla,
    /// C# e projetos.
    pub teal: Hsla,
    /// Dados, como JSON.
    pub olive: Hsla,
    pub breakpoint: Hsla,
    /// Linha em que o programa parou.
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

/// Fundo do editor, usado também em campos e quadros "afundados".
pub fn editor_background(cx: &App) -> Hsla {
    cx.theme().highlight_theme.style.editor_background.unwrap_or(cx.theme().background)
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::ThemeSet;
    use serde_json::Value;

    /// Caminhos de todos os valores do JSON, como `colors/border`.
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

    /// O kit ignora chaves que não conhece, então um erro de digitação passaria despercebido.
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
