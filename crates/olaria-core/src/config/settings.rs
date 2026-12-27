//! User preferences and application folders.

use std::{
    collections::BTreeMap,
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
    /// Options › Editor de Texto.
    pub editor: EditorOptions,
    /// Options › Editor de Texto › C#.
    pub language: crate::language::options::LanguageOptions,
    /// Options › Depuração.
    pub debugger: DebuggerOptions,
    /// Options › Controle do Código-Fonte › Git.
    pub git: GitOptions,
    /// "Abas e Janelas" options.
    pub tabs: TabSettings,
    /// Options › Ambiente › Lista de Tarefas: the comment tokens and their priority.
    pub task_tokens: Vec<crate::editing::tasks::TaskToken>,
    /// Options › Projetos e Soluções › Compilar e Executar.
    pub build: crate::dotnet::commands::BuildOptions,
    /// Testar › Executar testes após compilar and the run settings.
    pub tests: crate::dotnet::test_explorer::TestOptions,
}

/// Options of Visual Studio's "Ferramentas › Opções › Depuração".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DebuggerOptions {
    /// Steps and exceptions leave out the code of .NET and of the packages.
    pub just_my_code: bool,
    /// Steps go over properties and operators.
    pub skip_properties: bool,
    /// The calls without source show one by one in the stack.
    pub show_external_code: bool,
    /// Saving applies the change to the program that is being debugged.
    pub apply_on_save: bool,
    /// Starting with the debugger also starts "Recarga Dinâmica".
    pub hot_reload: bool,
}

impl Default for DebuggerOptions {
    fn default() -> Self {
        Self {
            just_my_code: true,
            skip_properties: true,
            show_external_code: false,
            apply_on_save: true,
            hot_reload: false,
        }
    }
}

/// Options of Visual Studio's "Configurações Globais do Git".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitOptions {
    /// "Rebase da branch local ao puxar".
    pub rebase_on_pull: bool,
    /// "Remover branches remotas ao buscar".
    pub prune: bool,
    /// "Mostrar blame na linha atual".
    pub inline_blame: bool,
}

impl Default for GitOptions {
    fn default() -> Self {
        Self { rebase_on_pull: false, prune: true, inline_blame: false }
    }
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

/// How the code looks, for all languages (Options › Editor de Texto › Todas as linguagens).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorVisuals {
    pub word_wrap: bool,
    /// The `↵` mark at the end of each part of a wrapped line.
    pub wrap_glyphs: bool,
    pub show_whitespace: bool,
    /// Highlights spaces at the end of lines in light red ("Mostrar só espaços no fim da linha").
    pub highlight_trailing_whitespace: bool,
    pub bracket_colors: bool,
    pub bracket_match: bool,
    pub highlight_references: bool,
    /// Columns with a vertical line, used when the `.editorconfig` has none.
    pub column_guides: Vec<usize>,
    /// The headers of the scopes stay at the top while scrolling ("Rolagem fixa").
    pub sticky_scroll: bool,
    /// Most header lines of the sticky scroll, 1 to 10.
    pub sticky_lines: u8,
    /// "Recolher #regions ao abrir arquivo".
    pub collapse_regions_on_open: bool,
    /// "Recolher usings ao abrir".
    pub collapse_usings_on_open: bool,
    /// Options › Editor de Texto › Barras de rolagem.
    pub scrollbar: ScrollbarOptions,
}

/// How the vertical scrollbar of the code looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollbarMode {
    /// A thin bar with the marks, Visual Studio's "Usar modo de barra".
    #[default]
    Bar,
    /// A miniature of the code, "Usar modo de mapa".
    Map,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MapWidth {
    Narrow,
    #[default]
    Medium,
    Wide,
}

impl MapWidth {
    /// Width in pixels at 100% scale.
    pub fn pixels(self) -> f32 {
        match self {
            Self::Narrow => 60.,
            Self::Medium => 100.,
            Self::Wide => 140.,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScrollbarOptions {
    pub mode: ScrollbarMode,
    pub map_width: MapWidth,
    /// "Mostrar visualização ao passar o mouse" over the map.
    pub map_preview: bool,
    /// Unsaved lines and the ones Git sees as changed.
    pub show_changes: bool,
    /// Errors and warnings.
    pub show_marks: bool,
    pub show_breakpoints: bool,
    pub show_cursor: bool,
}

impl Default for ScrollbarOptions {
    fn default() -> Self {
        Self {
            mode: ScrollbarMode::Bar,
            map_width: MapWidth::Medium,
            map_preview: true,
            show_changes: true,
            show_marks: true,
            show_breakpoints: true,
            show_cursor: true,
        }
    }
}

impl Default for EditorVisuals {
    fn default() -> Self {
        Self {
            word_wrap: false,
            wrap_glyphs: true,
            show_whitespace: false,
            highlight_trailing_whitespace: false,
            bracket_colors: true,
            bracket_match: true,
            highlight_references: true,
            column_guides: Vec::new(),
            sticky_scroll: true,
            sticky_lines: 5,
            collapse_regions_on_open: false,
            collapse_usings_on_open: false,
            scrollbar: ScrollbarOptions::default(),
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

/// What one language changes from [`EditorVisuals`]; what is missing comes from there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_wrap: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_whitespace: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bracket_colors: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight_references: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column_guides: Option<Vec<usize>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorOptions {
    #[serde(flatten)]
    pub all: EditorVisuals,
    /// By the editor's language name, like `csharp` or `markdown`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub languages: BTreeMap<String, EditorOverrides>,
}

impl EditorOptions {
    pub fn for_language(&self, language: &str) -> EditorVisuals {
        let mut visuals = self.all.clone();
        if let Some(overrides) = self.languages.get(language) {
            let pick = |value: Option<bool>, base: bool| value.unwrap_or(base);
            visuals.word_wrap = pick(overrides.word_wrap, visuals.word_wrap);
            visuals.show_whitespace = pick(overrides.show_whitespace, visuals.show_whitespace);
            visuals.bracket_colors = pick(overrides.bracket_colors, visuals.bracket_colors);
            visuals.highlight_references =
                pick(overrides.highlight_references, visuals.highlight_references);
            if let Some(columns) = &overrides.column_guides {
                visuals.column_guides.clone_from(columns);
            }
        }
        visuals
    }

    /// Adds the guide at `column`, or removes it if it is there.
    pub fn toggle_guide(&mut self, column: usize) {
        let guides = &mut self.all.column_guides;
        match guides.binary_search(&column) {
            Ok(ix) => {
                guides.remove(ix);
            }
            Err(ix) => guides.insert(ix, column),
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
            editor: EditorOptions::default(),
            language: Default::default(),
            debugger: DebuggerOptions::default(),
            git: GitOptions::default(),
            track_active: false,
            task_tokens: crate::editing::tasks::default_tokens(),
            build: Default::default(),
            tests: Default::default(),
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

    /// The user's code snippets, one folder per language.
    pub fn snippets_dir(&self) -> PathBuf {
        self.config.join("snippets")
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

    #[test]
    fn editor_options_default_like_visual_studio_and_load_from_old_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        std::fs::write(&file, r#"{"theme":"dark","editor":{"word_wrap":true}}"#).unwrap();
        let editor = Settings::load(&file).unwrap().editor;
        assert!(editor.all.word_wrap);
        assert!(editor.all.bracket_colors && editor.all.bracket_match && editor.all.wrap_glyphs);
        assert!(!editor.all.show_whitespace && editor.all.column_guides.is_empty());
    }

    #[test]
    fn a_language_overrides_only_what_it_says() {
        let mut editor = EditorOptions::default();
        editor.toggle_guide(120);
        editor.toggle_guide(80);
        assert_eq!(editor.all.column_guides, [80, 120]);
        let markdown = EditorOverrides { word_wrap: Some(true), ..Default::default() };
        editor.languages.insert("markdown".into(), markdown);
        let visuals = editor.for_language("markdown");
        assert!(visuals.word_wrap);
        assert_eq!(visuals.column_guides, [80, 120]);
        assert!(!editor.for_language("csharp").word_wrap);
        editor.toggle_guide(80);
        assert_eq!(editor.all.column_guides, [120]);

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let settings = Settings { editor, ..Default::default() };
        settings.save(&file).unwrap();
        assert_eq!(Settings::load(&file).unwrap(), settings);
    }
}
