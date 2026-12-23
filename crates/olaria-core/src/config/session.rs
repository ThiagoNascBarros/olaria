//! What was open in each solution, including text that had not been saved yet.

use std::{
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::layout::DocumentLayout;
use crate::{
    debug::{breakpoint::Breakpoint, eval::PinnedTip},
    editing::document::hash,
    files::remap,
    support::fs::{read_json, write_atomic, write_json},
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub documents: Vec<OpenDocument>,
    pub active: Option<PathBuf>,
    pub run: RunChoice,
    pub breakpoints: Vec<Breakpoint>,
    /// DataTips fixed in the code.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tips: Vec<PinnedTip>,
    /// How the tabs were arranged. Sessions saved before it open every tab in one group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<DocumentLayout>,
    /// "Mostrar todos os arquivos" in the solution tree.
    pub show_all_files: bool,
    /// Projects unloaded by "Descarregar projeto".
    pub unloaded: Vec<PathBuf>,
    /// "Mostrar projetos descarregados" of a solution filter.
    pub show_unloaded: bool,
    /// The bookmarks of the solution, with their folders.
    pub bookmarks: crate::editing::bookmarks::Bookmarks,
}

impl Session {
    /// Points everything at `from`, or inside it, to the same place in `to`, after a rename.
    pub fn remap_paths(&mut self, from: &Path, to: &Path) {
        let moved = |path: &mut PathBuf| {
            if let Some(new) = remap(path, from, to) {
                *path = new;
            }
        };
        self.documents.iter_mut().for_each(|document| moved(&mut document.path));
        self.active.iter_mut().for_each(moved);
        self.run.project.iter_mut().for_each(moved);
        self.run.several.iter_mut().for_each(|item| moved(&mut item.project));
        self.unloaded.iter_mut().for_each(moved);
        self.breakpoints.iter_mut().for_each(|point| moved(&mut point.path));
        self.tips.iter_mut().for_each(|tip| moved(&mut tip.path));
        self.bookmarks.remap_paths(from, to);
        if let Some(layout) = &mut self.layout {
            layout.remap_paths(from, to);
        }
    }

    /// Forgets everything at `path`, or inside it, after it was deleted.
    pub fn forget_under(&mut self, path: &Path) {
        self.documents.retain(|document| !document.path.starts_with(path));
        self.active = self.active.take().filter(|active| !active.starts_with(path));
        self.breakpoints.retain(|point| !point.path.starts_with(path));
        self.tips.retain(|tip| !tip.path.starts_with(path));
        self.run.several.retain(|item| !item.project.starts_with(path));
        self.bookmarks.forget_under(path);
        if let Some(layout) = &mut self.layout {
            layout.forget_under(path);
        }
    }
}

/// How the startup project is chosen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupMode {
    /// The project in `RunChoice::project`.
    #[default]
    Single,
    /// The project of the file being edited, as Visual Studio's "Seleção atual".
    CurrentSelection,
    /// The projects in `RunChoice::several`, together.
    Multiple,
}

/// What Start does with one of several startup projects.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupAction {
    #[default]
    None,
    Start,
    StartWithoutDebugging,
}

impl StartupAction {
    pub const ALL: [Self; 3] = [Self::None, Self::Start, Self::StartWithoutDebugging];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Nenhum",
            Self::Start => "Iniciar",
            Self::StartWithoutDebugging => "Iniciar sem depurar",
        }
    }
}

/// One of several startup projects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupProject {
    pub project: PathBuf,
    pub action: StartupAction,
}

/// What the Start button runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunChoice {
    pub project: Option<PathBuf>,
    pub startup: StartupMode,
    /// What to do with each project under [`StartupMode::Multiple`], in the order they start.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub several: Vec<StartupProject>,
    pub profile: Option<String>,
    /// Read by older versions; [`RunChoice::configuration`] takes its place.
    pub release: bool,
    /// The active solution configuration, `None`: Debug (or Release, from `release`).
    pub configuration: Option<String>,
    /// The active solution platform, `None`: Any CPU.
    pub platform: Option<String>,
    /// In a system terminal window, rather than in a tab.
    pub outside: bool,
}

impl RunChoice {
    /// The active solution configuration and platform.
    pub fn build_config(&self) -> crate::dotnet::configs::BuildConfig {
        let configuration = self
            .configuration
            .clone()
            .unwrap_or_else(|| String::from(if self.release { "Release" } else { "Debug" }));
        let platform =
            self.platform.clone().unwrap_or_else(|| crate::dotnet::configs::ANY_CPU.to_owned());
        crate::dotnet::configs::BuildConfig { configuration, platform }
    }

    /// The projects that start together, or nothing in the other modes.
    pub fn started_together(&self) -> impl Iterator<Item = &StartupProject> {
        let is_multiple = self.startup == StartupMode::Multiple;
        self.several.iter().filter(move |item| is_multiple && item.action != StartupAction::None)
    }

    pub fn set_build_config(&mut self, config: &crate::dotnet::configs::BuildConfig) {
        self.release = config.configuration == "Release";
        self.configuration = Some(config.configuration.clone());
        self.platform = Some(config.platform.clone());
    }
}

/// "Definir como projeto de inicialização": this project, with its first launch profile.
pub fn set_startup(choice: &mut RunChoice, project: &Path, profiles: &[String]) {
    choice.project = Some(project.to_path_buf());
    choice.profile = profiles.first().cloned();
    choice.startup = StartupMode::Single;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenDocument {
    pub path: PathBuf,
    /// Cursor line and column, starting at 0.
    pub cursor: (u32, u32),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<Unsaved>,
    /// Collapsed regions (OLARIA-031).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folds: Vec<crate::editing::outline::FoldMark>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unsaved {
    pub text: String,
    /// Version of the file the edit was based on. See `Document::disk_hash`.
    pub disk_hash: u64,
}

#[derive(Debug, Clone)]
pub struct SessionStore {
    dir: PathBuf,
}

impl SessionStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn file(&self, solution: &Path) -> PathBuf {
        // The path with its slashes replaced: readable and collision-free, as `%` is replaced too.
        let name = solution.to_string_lossy().replace('%', "%25").replace('/', "%2F");
        // File names are limited to 255 bytes; the end is the part that tells projects apart.
        let start = name.ceil_char_boundary(name.len().saturating_sub(200));
        // The truncated start still has to tell two copies of the same project apart.
        let prefix = match start {
            0 => String::new(),
            _ => format!("{:016x}-", hash(solution.as_os_str().as_encoded_bytes())),
        };
        self.dir.join(format!("{prefix}{}.json", &name[start..]))
    }

    pub fn load(&self, solution: &Path) -> io::Result<Session> {
        read_json(&self.file(solution))
    }

    /// Stores elsewhere the unsaved text of a document that no longer opens.
    pub fn recover(&self, document: &OpenDocument) -> Option<PathBuf> {
        let text = &document.unsaved.as_ref()?.text;
        let dir = self.dir.with_file_name("recovered");
        std::fs::create_dir_all(&dir).ok()?;
        let name = document.path.file_name()?.to_string_lossy();
        // Content in the name: the same text is not repeated, and different texts do not collide.
        let file = dir.join(format!("{:016x}-{name}", hash(text.as_bytes())));
        write_atomic(&file, text.as_bytes()).ok()?;
        Some(file)
    }

    pub fn save(&self, solution: &Path, session: &Session) -> io::Result<()> {
        write_json(&self.file(solution), session)
    }

    /// After renaming the solution file: its session moves to the new name, with the paths that
    /// pointed to the old file.
    pub fn rename(&self, old: &Path, new: &Path) -> io::Result<()> {
        let (from, to) = (self.file(old), self.file(new));
        if !from.exists() {
            return Ok(());
        }
        let mut session: Session = read_json(&from)?;
        session.remap_paths(old, new);
        write_json(&to, &session)?;
        std::fs::remove_file(from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_moves_the_session_to_the_new_solution_name() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path().join("sessions"));
        let (old, new) = (Path::new("/p/Loja.slnx"), Path::new("/p/Mercado.slnx"));
        store.rename(old, new).unwrap();
        let session = Session {
            documents: vec![OpenDocument {
                path: "/p/Loja.Cli/Program.cs".into(),
                cursor: (3, 1),
                unsaved: None,
                folds: Vec::new(),
            }],
            active: Some("/p/Loja.slnx".into()),
            ..Default::default()
        };
        store.save(old, &session).unwrap();
        store.rename(old, new).unwrap();
        let moved = store.load(new).unwrap();
        assert_eq!(moved.documents[0].cursor, (3, 1));
        assert_eq!(moved.active, Some(new.to_path_buf()));
        assert!(!store.file(old).exists());
    }

    #[test]
    fn a_session_saved_before_the_startup_mode_still_loads() {
        let old = r#"{"project":"/p/Loja.Cli/Loja.Cli.csproj","profile":null,"release":true}"#;
        let choice: RunChoice = serde_json::from_str(old).unwrap();
        assert_eq!(choice.startup, StartupMode::Single);
        assert!(choice.release);
        assert_eq!(choice.project, Some("/p/Loja.Cli/Loja.Cli.csproj".into()));
    }

    #[test]
    fn several_projects_start_together_only_in_their_mode() {
        let item = |name: &str, action| StartupProject { project: name.into(), action };
        let mut choice = RunChoice {
            several: vec![
                item("/p/Api.csproj", StartupAction::Start),
                item("/p/Cli.csproj", StartupAction::None),
                item("/p/Worker.csproj", StartupAction::StartWithoutDebugging),
            ],
            ..RunChoice::default()
        };
        assert_eq!(choice.started_together().count(), 0);
        choice.startup = StartupMode::Multiple;
        let names: Vec<_> = choice.started_together().map(|item| item.project.clone()).collect();
        assert_eq!(names, [PathBuf::from("/p/Api.csproj"), "/p/Worker.csproj".into()]);
        let saved = serde_json::to_string(&choice).unwrap();
        assert_eq!(serde_json::from_str::<RunChoice>(&saved).unwrap(), choice);
    }

    #[test]
    fn set_startup_changes_the_project_and_takes_the_first_profile() {
        let mut choice = RunChoice { profile: Some("https".into()), ..Default::default() };
        set_startup(&mut choice, Path::new("/p/Api/Api.csproj"), &["http".into(), "https".into()]);
        assert_eq!(choice.project, Some("/p/Api/Api.csproj".into()));
        assert_eq!(choice.profile, Some("http".into()));
        assert_eq!(choice.startup, StartupMode::Single);
    }

    #[test]
    fn remap_paths_moves_documents_run_and_breakpoints() {
        let point = |path: &str| Breakpoint { path: path.into(), line: 1, condition: None };
        let mut session = Session {
            documents: vec![
                OpenDocument {
                    path: "/a/Mod/P.cs".into(),
                    cursor: (0, 0),
                    unsaved: None,
                    folds: Vec::new(),
                },
                OpenDocument {
                    path: "/a/Modelos/P.cs".into(),
                    cursor: (0, 0),
                    unsaved: None,
                    folds: Vec::new(),
                },
            ],
            active: Some("/a/Mod/P.cs".into()),
            run: RunChoice { project: Some("/a/Mod/M.csproj".into()), ..Default::default() },
            breakpoints: vec![point("/a/Mod/P.cs"), point("/a/Outro.cs")],
            layout: None,
            show_all_files: false,
            ..Session::default()
        };
        session.remap_paths(Path::new("/a/Mod"), Path::new("/a/Dominio"));
        let paths: Vec<_> = session.documents.iter().map(|d| d.path.clone()).collect();
        assert_eq!(paths, [PathBuf::from("/a/Dominio/P.cs"), "/a/Modelos/P.cs".into()]);
        assert_eq!(session.active, Some("/a/Dominio/P.cs".into()));
        assert_eq!(session.run.project, Some("/a/Dominio/M.csproj".into()));
        assert_eq!(session.breakpoints, [point("/a/Dominio/P.cs"), point("/a/Outro.cs")]);
    }

    #[test]
    fn forget_under_drops_documents_and_breakpoints_inside() {
        let point = |path: &str| Breakpoint { path: path.into(), line: 1, condition: None };
        let document = |path: &str| OpenDocument {
            path: path.into(),
            cursor: (0, 0),
            unsaved: None,
            folds: Vec::new(),
        };
        let mut session = Session {
            documents: vec![document("/a/Mod/P.cs"), document("/a/Modelos/P.cs")],
            active: Some("/a/Mod/P.cs".into()),
            run: RunChoice::default(),
            breakpoints: vec![point("/a/Mod/P.cs"), point("/a/Outro.cs")],
            layout: None,
            show_all_files: false,
            ..Session::default()
        };
        session.forget_under(Path::new("/a/Mod"));
        assert_eq!(session.documents, [document("/a/Modelos/P.cs")]);
        assert_eq!(session.active, None);
        assert_eq!(session.breakpoints, [point("/a/Outro.cs")]);
    }

    #[test]
    fn each_solution_has_its_own_session() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path().join("sessoes"));
        let session = Session {
            documents: vec![OpenDocument {
                path: "/a/Program.cs".into(),
                cursor: (3, 7),
                unsaved: Some(Unsaved { text: "olá\n".into(), disk_hash: u64::MAX }),
                folds: vec![crate::editing::outline::FoldMark { line: 2, hash: 7 }],
            }],
            active: Some("/a/Program.cs".into()),
            run: RunChoice { release: true, ..Default::default() },
            breakpoints: vec![Breakpoint { path: "/a/B.cs".into(), line: 4, condition: None }],
            layout: Some(DocumentLayout {
                root: crate::config::layout::LayoutNode::Group {
                    tabs: vec![crate::config::layout::TabEntry::new("/a/Program.cs")],
                    active: 0,
                },
            }),
            show_all_files: true,
            ..Session::default()
        };
        store.save(Path::new("/a/Loja.slnx"), &session).unwrap();

        assert_eq!(store.load(Path::new("/a/Loja.slnx")).unwrap(), session);
        assert_eq!(store.load(Path::new("/a%2FLoja.slnx")).unwrap(), Session::default());
        let recovered = store.recover(&session.documents[0]).unwrap();
        assert_eq!(std::fs::read_to_string(recovered).unwrap(), "olá\n");
        let deep = PathBuf::from(format!("/{}/É.slnx", "á".repeat(500)));
        store.save(&deep, &session).unwrap();
        assert_eq!(store.load(&deep).unwrap(), session);
        let copy = Path::new("/copia").join(deep.strip_prefix("/").unwrap());
        assert_eq!(store.load(&copy).unwrap(), Session::default());
    }
}
