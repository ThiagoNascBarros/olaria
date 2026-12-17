//! Creating, renaming, copying and moving files and folders of the tree.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use thiserror::Error;

use super::names::{FileNameError, validate_file_name};

#[derive(Debug, Error)]
pub enum FileOpError {
    #[error(transparent)]
    Name(#[from] FileNameError),
    #[error("Já existe {0} aqui.")]
    Exists(String),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

impl FileOpError {
    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> Self + '_ {
        move |source| Self::Io { path: path.to_path_buf(), source }
    }
}

/// `NovaPasta1`, `NovaPasta2`… the first one that does not exist in `parent`.
pub fn suggest_folder_name(parent: &Path) -> String {
    (1..)
        .map(|number| format!("NovaPasta{number}"))
        .find(|name| !parent.join(name).exists())
        .unwrap_or_default()
}

/// Creates an empty folder. Fails if anything with that name is already there.
pub fn create_folder(parent: &Path, name: &str) -> Result<PathBuf, FileOpError> {
    validate_file_name(name)?;
    let path = parent.join(name);
    match fs::create_dir(&path) {
        Ok(()) => Ok(path),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            Err(FileOpError::Exists(name.to_owned()))
        }
        Err(error) => Err(FileOpError::io(&path)(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_folder_name_counts_up() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(suggest_folder_name(dir.path()), "NovaPasta1");
        fs::create_dir(dir.path().join("NovaPasta1")).unwrap();
        fs::write(dir.path().join("NovaPasta2"), "").unwrap();
        assert_eq!(suggest_folder_name(dir.path()), "NovaPasta3");
    }

    #[test]
    fn creates_the_folder_once() {
        let dir = tempfile::tempdir().unwrap();
        let created = create_folder(dir.path(), "Modelos").unwrap();
        assert!(created.is_dir());
        let error = create_folder(dir.path(), "Modelos").unwrap_err();
        assert_eq!(error.to_string(), "Já existe Modelos aqui.");
    }

    #[test]
    fn invalid_names_create_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(create_folder(dir.path(), "").unwrap_err().to_string(), "Digite um nome.");
        assert_eq!(
            create_folder(dir.path(), "a/b").unwrap_err().to_string(),
            "O nome não pode ter /."
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
