//! Preferências do usuário e pastas do aplicativo.

use std::{
    env, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::support::fs::{read_json, write_json};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    /// Acompanha o tema do sistema.
    #[default]
    System,
    Light,
    Dark,
}

/// Quando gravar sozinho o que foi digitado.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AutoSave {
    /// Pouco depois de o usuário parar de digitar.
    #[default]
    AfterDelay,
    /// Ao trocar de aba ou de janela.
    OnLeave,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    /// Tamanho de toda a interface, em porcentagem.
    pub app_scale: u16,
    /// Tamanho do código, em porcentagem, por cima da escala.
    pub editor_zoom: u16,
    pub auto_save: AutoSave,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            app_scale: 100,
            editor_zoom: 100,
            auto_save: AutoSave::default(),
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

/// Onde a Olaria guarda seus arquivos, conforme a especificação XDG.
#[derive(Debug, Clone)]
pub struct AppDirs {
    pub home: PathBuf,
    pub config: PathBuf,
    pub state: PathBuf,
    pub data: PathBuf,
}

impl AppDirs {
    /// `None` quando o sistema não informa a pasta pessoal.
    pub fn from_env() -> Option<Self> {
        let home = env::home_dir().filter(|home| home.is_absolute())?;
        // A especificação manda ignorar valores relativos.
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

    /// Programas que a Olaria baixa, como o servidor do C#.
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
}
