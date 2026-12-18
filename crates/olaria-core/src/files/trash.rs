//! The user's trash, as the freedesktop.org "Trash" specification describes it, and deleting for
//! good when the trash is on another file system.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::ops::FileOpError;

/// How a file left its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrashOutcome {
    /// In the trash, under this name in `files/`.
    Trashed(PathBuf),
    /// The trash is on another file system: nothing moved. Ask before deleting for good.
    OtherFilesystem,
}

#[derive(Debug, Clone)]
pub struct Trash {
    dir: PathBuf,
}

impl Trash {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// `$XDG_DATA_HOME/Trash`, or `~/.local/share/Trash`. Takes the environment as a parameter,
    /// so tests choose it.
    pub fn for_user(env: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let data = env("XDG_DATA_HOME")
            .filter(|dir| Path::new(dir).is_absolute())
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(env("HOME")?).join(".local/share")))?;
        Some(Self::new(data.join("Trash")))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whether `dir` is on the same disk as the trash, so that a move into the trash is a rename.
    #[cfg(unix)]
    pub fn same_disk(&self, dir: &Path) -> bool {
        use std::os::unix::fs::MetadataExt as _;
        if fs::create_dir_all(&self.dir).is_err() {
            return false;
        }
        match (fs::metadata(&self.dir), fs::metadata(dir)) {
            (Ok(trash), Ok(dir)) => trash.dev() == dir.dev(),
            _ => false,
        }
    }

    /// Whether `dir` is on the same disk as the trash. Off Unix, the move to the trash decides.
    #[cfg(not(unix))]
    pub fn same_disk(&self, _dir: &Path) -> bool {
        true
    }

    /// Moves a file or folder to the trash, with the `.trashinfo` that lets the file manager put
    /// it back. The info file is written first, as the specification asks.
    pub fn put(&self, path: &Path) -> Result<TrashOutcome, FileOpError> {
        let (files, info) = (self.dir.join("files"), self.dir.join("info"));
        for dir in [&files, &info] {
            fs::create_dir_all(dir).map_err(FileOpError::io(dir))?;
        }
        let path = std::path::absolute(path).map_err(FileOpError::io(path))?;
        let base = path.file_name().map(|name| name.to_string_lossy().into_owned());
        let base = base.unwrap_or_default();
        let deleted_at = jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S").to_string();
        let text = format!(
            "[Trash Info]\nPath={}\nDeletionDate={deleted_at}\n",
            url_encode(&path.to_string_lossy())
        );
        for number in 1.. {
            let name = if number == 1 { base.clone() } else { format!("{base}.{number}") };
            let target = files.join(&name);
            if fs::symlink_metadata(&target).is_ok() {
                continue;
            }
            let info_file = info.join(format!("{name}.trashinfo"));
            let mut created = match fs::File::create_new(&info_file) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(FileOpError::io(&info_file)(error)),
            };
            let written = io::Write::write_all(&mut created, text.as_bytes());
            if let Err(error) = written {
                fs::remove_file(&info_file).ok();
                return Err(FileOpError::io(&info_file)(error));
            }
            return match fs::rename(&path, &target) {
                Ok(()) => Ok(TrashOutcome::Trashed(target)),
                Err(error) => {
                    fs::remove_file(&info_file).ok();
                    match error.kind() {
                        io::ErrorKind::CrossesDevices => Ok(TrashOutcome::OtherFilesystem),
                        _ => Err(FileOpError::io(&path)(error)),
                    }
                }
            };
        }
        unreachable!("there is always a free name")
    }
}

/// Deletes a file or a folder with everything in it, with no way back.
pub fn delete_permanently(path: &Path) -> Result<(), FileOpError> {
    let metadata = fs::symlink_metadata(path).map_err(FileOpError::io(path))?;
    let result = match metadata.is_dir() {
        true => fs::remove_dir_all(path),
        false => fs::remove_file(path),
    };
    result.map_err(FileOpError::io(path))
}

/// How many files a folder holds, at any depth, for the confirmation message.
pub fn count_files(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => count_files(&entry.path()),
            Ok(_) => 1,
            Err(_) => 0,
        })
        .sum()
}

/// `%`-encodes every byte outside `A-Za-z0-9-._~/`, as the `Path=` key wants.
fn url_encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(trash: &Trash, name: &str) -> String {
        fs::read_to_string(trash.dir().join(format!("info/{name}.trashinfo"))).unwrap()
    }

    #[test]
    fn trash_for_user_follows_xdg_data_home_or_home() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string())
        };
        let xdg = Trash::for_user(env(&[("XDG_DATA_HOME", "/dados"), ("HOME", "/h")])).unwrap();
        assert_eq!(xdg.dir(), Path::new("/dados/Trash"));
        let home = Trash::for_user(env(&[("XDG_DATA_HOME", "relativo"), ("HOME", "/h")])).unwrap();
        assert_eq!(home.dir(), Path::new("/h/.local/share/Trash"));
        assert!(Trash::for_user(env(&[])).is_none());
    }

    #[test]
    fn file_goes_to_the_trash_with_its_info() {
        let dir = tempfile::tempdir().unwrap();
        let trash = Trash::new(dir.path().join("Trash"));
        let file = dir.path().join("Ação e espaço.cs");
        fs::write(&file, "x").unwrap();

        let outcome = trash.put(&file).unwrap();
        let target = trash.dir().join("files/Ação e espaço.cs");
        assert_eq!(outcome, TrashOutcome::Trashed(target.clone()));
        assert!(!file.exists());
        assert_eq!(fs::read_to_string(target).unwrap(), "x");
        let text = info(&trash, "Ação e espaço.cs");
        let encoded = url_encode(&dir.path().to_string_lossy());
        assert!(text.starts_with("[Trash Info]\n"), "{text}");
        assert!(text.contains(&format!("Path={encoded}/A%C3%A7%C3%A3o%20e%20espa%C3%A7o.cs\n")));
        let date = text.lines().find_map(|line| line.strip_prefix("DeletionDate=")).unwrap();
        assert_eq!(date.len(), "2026-12-17T10:00:00".len(), "{date}");
    }

    #[test]
    fn same_name_twice_does_not_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let trash = Trash::new(dir.path().join("Trash"));
        for text in ["um", "dois"] {
            let folder = dir.path().join("Modelos");
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("Pedido.cs"), text).unwrap();
            trash.put(&folder).unwrap();
        }
        let files = trash.dir().join("files");
        assert_eq!(fs::read_to_string(files.join("Modelos/Pedido.cs")).unwrap(), "um");
        assert_eq!(fs::read_to_string(files.join("Modelos.2/Pedido.cs")).unwrap(), "dois");
        assert!(info(&trash, "Modelos.2").contains("/Modelos\n"));
    }

    #[test]
    fn a_failed_move_leaves_no_info_behind() {
        let dir = tempfile::tempdir().unwrap();
        let trash = Trash::new(dir.path().join("Trash"));
        let missing = dir.path().join("Sumiu.cs");
        assert!(matches!(trash.put(&missing), Err(FileOpError::Io { .. })));
        let infos = fs::read_dir(trash.dir().join("info")).unwrap().count();
        assert_eq!(infos, 0);
    }

    #[test]
    fn permanent_delete_and_count() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Modelos");
        fs::create_dir_all(folder.join("Sub")).unwrap();
        fs::write(folder.join("A.cs"), "").unwrap();
        fs::write(folder.join("Sub/B.cs"), "").unwrap();
        assert_eq!(count_files(&folder), 2);
        delete_permanently(&folder).unwrap();
        assert!(!folder.exists());
        assert!(delete_permanently(&folder).is_err());
    }
}
