//! Creating, renaming, copying and moving files and folders of the tree.

use std::{
    collections::HashSet,
    ffi::OsStr,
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
    #[error("Não é possível colar uma pasta dentro dela mesma.")]
    IntoItself,
    #[error("{} não é uma pasta.", .0.display())]
    NotAFolder(PathBuf),
    #[error("A lixeira fica em outro disco: não foi possível substituir {0}.")]
    NoTrash(String),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

impl FileOpError {
    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> Self + '_ {
        move |source| Self::Io { path: path.to_path_buf(), source }
    }
}

/// Names of the entries directly inside `parent`. Empty when it cannot be read.
///
/// Read once, before a name is typed, so that checking each key press does no disk access.
pub fn child_names(parent: &Path) -> HashSet<String> {
    fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

/// `NovaPasta1`, `NovaPasta2`… the first one not in `names`.
pub fn suggest_folder_name_among(names: &HashSet<String>) -> String {
    (1..)
        .map(|number| format!("NovaPasta{number}"))
        .find(|name| !names.contains(name))
        .unwrap_or_default()
}

/// `NovaPasta1`, `NovaPasta2`… the first one that does not exist in `parent`.
pub fn suggest_folder_name(parent: &Path) -> String {
    suggest_folder_name_among(&child_names(parent))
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

/// Gives a file or folder a new name in the same folder, and returns its new path.
///
/// A change of case only (`pedido.cs` → `Pedido.cs`) goes through a temporary name, so it also
/// works on file systems that ignore case.
pub fn rename(from: &Path, new_name: &str) -> Result<PathBuf, FileOpError> {
    validate_file_name(new_name)?;
    let parent = from.parent().unwrap_or(Path::new(""));
    let to = parent.join(new_name);
    let old_name = from.file_name().map(OsStr::to_string_lossy).unwrap_or_default();
    if old_name == new_name {
        return Ok(to);
    }
    if old_name.to_lowercase() == new_name.to_lowercase() {
        let temporary = parent.join(format!(".olaria-rename-{new_name}"));
        fs::rename(from, &temporary).map_err(FileOpError::io(from))?;
        return match fs::rename(&temporary, &to) {
            Ok(()) => Ok(to),
            Err(error) => {
                // Puts it back, so nothing points to a name that is not there.
                fs::rename(&temporary, from).ok();
                Err(FileOpError::io(&to)(error))
            }
        };
    }
    if fs::symlink_metadata(&to).is_ok() {
        return Err(FileOpError::Exists(new_name.to_owned()));
    }
    fs::rename(from, &to).map_err(FileOpError::io(from))?;
    Ok(to)
}

/// Where `path` is after `from` became `to`: itself if it is `from`, or the same place inside it.
/// `None` when `path` is not in `from`. Compares whole names: `/a/Mod` is not inside `/a/Modelos`.
pub fn remap(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) })
}

/// The files that go along with a page when it is renamed, as `Menu.razor.css` with `Menu.razor`:
/// from and to. `siblings` are the names in the folder.
pub fn companions(
    from: &Path,
    to: &Path,
    siblings: impl IntoIterator<Item = String>,
) -> Vec<(PathBuf, PathBuf)> {
    let (Some(old), Some(new)) = (from.file_name(), to.file_name()) else { return Vec::new() };
    let (old, new) = (old.to_string_lossy(), new.to_string_lossy());
    let mut found: Vec<_> = siblings
        .into_iter()
        .filter_map(|name| {
            let rest = name.strip_prefix(old.as_ref())?;
            rest.starts_with('.')
                .then(|| (from.with_file_name(&name), to.with_file_name(format!("{new}{rest}"))))
        })
        .collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_takes_its_code_and_style_along() {
        let names = ["Menu.razor", "Menu.razor.css", "Menu.razor.cs", "Menu.razors", "Menu.cs"];
        let found = companions(
            Path::new("/a/Menu.razor"),
            Path::new("/a/Topo.razor"),
            names.map(str::to_owned),
        );
        let paths = |old: &str, new: &str| (PathBuf::from(old), PathBuf::from(new));
        assert_eq!(
            found,
            [
                paths("/a/Menu.razor.cs", "/a/Topo.razor.cs"),
                paths("/a/Menu.razor.css", "/a/Topo.razor.css"),
            ]
        );
    }

    #[test]
    fn rename_gives_the_new_path_and_refuses_an_existing_name() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Pedido.cs");
        fs::write(&file, "class Pedido {}").unwrap();
        fs::write(dir.path().join("Cliente.cs"), "").unwrap();

        let error = rename(&file, "Cliente.cs").unwrap_err();
        assert_eq!(error.to_string(), "Já existe Cliente.cs aqui.");
        assert!(file.exists());
        assert!(matches!(rename(&file, "a/b"), Err(FileOpError::Name(_))));

        let renamed = rename(&file, "Encomenda.cs").unwrap();
        assert_eq!(renamed, dir.path().join("Encomenda.cs"));
        assert_eq!(fs::read_to_string(&renamed).unwrap(), "class Pedido {}");
        assert!(!file.exists());
    }

    #[test]
    fn rename_to_the_same_name_does_nothing_and_case_alone_works() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pedido.cs");
        fs::write(&file, "x").unwrap();
        assert_eq!(rename(&file, "pedido.cs").unwrap(), file);

        let renamed = rename(&file, "Pedido.cs").unwrap();
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["Pedido.cs"]);
        assert_eq!(fs::read_to_string(renamed).unwrap(), "x");
    }

    #[test]
    fn rename_moves_a_folder_with_its_contents() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Modelos");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("Pedido.cs"), "").unwrap();
        let renamed = rename(&folder, "Dominio").unwrap();
        assert!(renamed.join("Pedido.cs").is_file());
    }

    #[test]
    fn remap_follows_the_renamed_path_only() {
        let (from, to) = (Path::new("/a/Mod"), Path::new("/a/Dominio"));
        assert_eq!(remap(Path::new("/a/Mod"), from, to).unwrap(), Path::new("/a/Dominio"));
        assert_eq!(
            remap(Path::new("/a/Mod/x/P.cs"), from, to).unwrap(),
            Path::new("/a/Dominio/x/P.cs")
        );
        assert_eq!(remap(Path::new("/a/Modelos/P.cs"), from, to), None);
        assert_eq!(remap(Path::new("/b/P.cs"), from, to), None);
    }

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
