//! O que estava aberto em cada solução, inclusive o texto que ainda não tinha sido salvo.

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

/// O que o botão Iniciar executa.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunChoice {
    pub project: Option<PathBuf>,
    pub profile: Option<String>,
    pub release: bool,
    /// Em uma janela do terminal do sistema, e não em uma aba.
    pub outside: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenDocument {
    pub path: PathBuf,
    /// Linha e coluna do cursor, a partir de 0.
    pub cursor: (u32, u32),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<Unsaved>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unsaved {
    pub text: String,
    /// Versão do arquivo sobre a qual a edição foi feita. Veja `Document::disk_hash`.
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
        // O caminho com as barras trocadas: legível e sem colisão, já que `%` também é trocado.
        let name = solution.to_string_lossy().replace('%', "%25").replace('/', "%2F");
        // Nomes de arquivo têm limite de 255 bytes; o fim é a parte que distingue projetos.
        let start = name.ceil_char_boundary(name.len().saturating_sub(200));
        // O começo cortado ainda precisa distinguir duas cópias do mesmo projeto.
        let prefix = match start {
            0 => String::new(),
            _ => format!("{:016x}-", hash(solution.as_os_str().as_encoded_bytes())),
        };
        self.dir.join(format!("{prefix}{}.json", &name[start..]))
    }

    pub fn load(&self, solution: &Path) -> io::Result<Session> {
        read_json(&self.file(solution))
    }

    /// Guarda em outro lugar o texto não salvo de um documento que não abre mais.
    pub fn recover(&self, document: &OpenDocument) -> Option<PathBuf> {
        let text = &document.unsaved.as_ref()?.text;
        let dir = self.dir.with_file_name("recovered");
        std::fs::create_dir_all(&dir).ok()?;
        let name = document.path.file_name()?.to_string_lossy();
        // O conteúdo no nome: o mesmo texto não se repete, e textos diferentes não se sobrepõem.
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
