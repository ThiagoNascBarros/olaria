//! User preferences and application folders.

use std::{
    env, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::support::fs::{read_json, write_json};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    /// Follows the system theme.
    #[default]
    System,
    Light,
    Dark,
}

/// When to save what was typed automatically.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AutoSave {
    /// Shortly after the user stops typing.
    #[default]
    AfterDelay,
    /// When switching tabs or windows.
    OnLeave,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    /// Size of the whole interface, as a percentage.
    pub app_scale: u16,
    /// Size of the code, as a percentage, on top of the scale.
    pub editor_zoom: u16,
    pub auto_save: AutoSave,
    /// "Abas e Janelas" options.
    pub tabs: TabSettings,
}

/// Where the tabs of each editor group are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabPlacement {
    #[default]
    Top,
    Left,
    Right,
}

/// When the close button of a tab shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CloseButton {
    #[default]
    Always,
    OnHover,
}

/// Options of Visual Studio's "Ferramentas › Opções › Ambiente › Abas e Janelas".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabSettings {
    pub placement: TabPlacement,
    /// Tabs wrap onto more rows instead of scrolling.
    pub multi_row: bool,
    /// Pinned tabs get a row of their own.
    pub pinned_row: bool,
    /// A colored line under each tab, one color per project.
    pub color_by_project: bool,
    pub close_button: CloseButton,
    /// New tabs go to the left, after the pinned ones, instead of the right.
    pub insert_left: bool,
    /// A single click opens a file in the preview tab.
    pub preview: bool,
    /// Where the preview tab is used: the "Soluções" tree, "Localizar" and "Ir para".
    pub preview_from_explorer: bool,
    pub preview_from_find: bool,
    pub preview_from_go_to: bool,
}

impl Default for TabSettings {
    fn default() -> Self {
        Self {
            placement: TabPlacement::Top,
            multi_row: false,
            pinned_row: false,
            color_by_project: false,
            close_button: CloseButton::Always,
            insert_left: false,
            preview: true,
            preview_from_explorer: true,
            preview_from_find: true,
            preview_from_go_to: true,
        }
    }
}

/// What opened a file, which decides whether it opens in the preview tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenSource {
    Explorer,
    Find,
    GoTo,
}

impl TabSettings {
    pub fn previews(&self, source: OpenSource) -> bool {
        self.preview
            && match source {
                OpenSource::Explorer => self.preview_from_explorer,
                OpenSource::Find => self.preview_from_find,
                OpenSource::GoTo => self.preview_from_go_to,
            }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            app_scale: 100,
            editor_zoom: 100,
            auto_save: AutoSave::default(),
            tabs: TabSettings::default(),
        }
    }
}

impl Settings {
    pub fn load(file: &Path) -> io::Result<Self> {
        read_json(file)
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        write_json(file, self)
    }
}

/// Where Olaria keeps its files, following the XDG specification.
#[derive(Debug, Clone)]
pub struct AppDirs {
    pub home: PathBuf,
    pub config: PathBuf,
    pub state: PathBuf,
    pub data: PathBuf,
}

impl AppDirs {
    /// `None` when the system does not report the home folder.
    pub fn from_env() -> Option<Self> {
        let home = env::home_dir().filter(|home| home.is_absolute())?;
        // The specification says to ignore relative values.
        let base = |variable: &str, default: &str| {
            env::var_os(variable)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| home.join(default))
                .join("olaria")
        };
        Some(Self {
            config: base("XDG_CONFIG_HOME", ".config"),
            state: base("XDG_STATE_HOME", ".local/state"),
            data: base("XDG_DATA_HOME", ".local/share"),
            home,
        })
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.json")
    }

    /// The user's trash: next to Olaria's own data, in `$XDG_DATA_HOME/Trash`.
    pub fn trash(&self) -> crate::files::Trash {
        crate::files::Trash::new(self.data.parent().unwrap_or(&self.data).join("Trash"))
    }

    /// Programs that Olaria downloads, like the C# server.
    pub fn tools_dir(&self) -> PathBuf {
        self.data.join("tools")
    }

    pub fn sessions_dir(&self) -> PathBuf {
        self.state.join("sessions")
    }

    pub fn recent_file(&self) -> PathBuf {
        self.state.join("recent.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("olaria/settings.json");
        assert_eq!(Settings::load(&file).unwrap(), Settings::default());
        let settings =
            Settings { theme: ThemeChoice::Dark, editor_zoom: 150, ..Default::default() };
        settings.save(&file).unwrap();
        assert_eq!(Settings::load(&file).unwrap(), settings);
    }

    #[test]
    fn tab_options_have_visual_studio_defaults_and_old_files_still_load() {
        let old: Settings = serde_json::from_str(r#"{"theme":"dark","app_scale":125}"#).unwrap();
        assert_eq!(old.tabs, TabSettings::default());
        assert_eq!(old.app_scale, 125);
        let partial: TabSettings = serde_json::from_str(r#"{"placement":"left"}"#).unwrap();
        assert_eq!(partial.placement, TabPlacement::Left);
        assert!(partial.preview && partial.previews(OpenSource::Explorer));
        let off = TabSettings { preview_from_find: false, ..Default::default() };
        assert!(!off.previews(OpenSource::Find) && off.previews(OpenSource::GoTo));
        let none = TabSettings { preview: false, ..Default::default() };
        assert!(!none.previews(OpenSource::Explorer));
    }
}
