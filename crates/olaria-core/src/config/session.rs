//! What was open in each solution, including text that had not been saved yet.

use std::{
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    debug::breakpoint::Breakpoint,
    editing::document::hash,
    support::fs::{read_json, write_atomic, write_json},
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub documents: Vec<OpenDocument>,
    pub active: Option<PathBuf>,
    pub run: RunChoice,
    pub breakpoints: Vec<Breakpoint>,
}

/// What the Start button runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunChoice {
    pub project: Option<PathBuf>,
    pub profile: Option<String>,
    pub release: bool,
    /// In a system terminal window, rather than in a tab.
    pub outside: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenDocument {
    pub path: PathBuf,
    /// Cursor line and column, starting at 0.
    pub cursor: (u32, u32),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<Unsaved>,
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_solution_has_its_own_session() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path().join("sessoes"));
        let session = Session {
            documents: vec![OpenDocument {
                path: "/a/Program.cs".into(),
                cursor: (3, 7),
                unsaved: Some(Unsaved { text: "olá\n".into(), disk_hash: u64::MAX }),
            }],
            active: Some("/a/Program.cs".into()),
            run: RunChoice { release: true, ..Default::default() },
            breakpoints: vec![Breakpoint { path: "/a/B.cs".into(), line: 4, condition: None }],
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
