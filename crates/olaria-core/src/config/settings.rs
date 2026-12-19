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
    /// "Acompanhar item ativo": the solution tree selects the file of each tab switched to.
    pub track_active: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            app_scale: 100,
            editor_zoom: 100,
            auto_save: AutoSave::default(),
            track_active: false,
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

    /// "Modelos de projeto recentes" of the new project screen.
    pub fn recent_templates_file(&self) -> PathBuf {
        self.state.join("recent-templates.json")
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
}
