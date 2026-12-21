use std::{
    fs,
    io::{self, Write},
    path::Path,
};

/// Writes to a neighbouring temporary file and renames it, so a file is never left half-written.
/// Keeps the existing file's permissions and writes to the target of a symbolic link.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = match fs::canonicalize(path) {
        Ok(real) => real,
        // Renaming over a broken link would replace it with a regular file.
        Err(error) if error.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            // Created empty first so it gets the user's default permissions, copied below.
            fs::File::create_new(path)?;
            path.to_path_buf()
        }
        Err(error) => return Err(error),
    };
    let dir = target.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));

    let mut file = tempfile::Builder::new().prefix(".olaria-").tempfile_in(dir)?;
    file.write_all(bytes)?;
    if let Ok(metadata) = fs::metadata(&target) {
        // Renaming over it would ignore the original file's "read-only" flag.
        if metadata.permissions().readonly() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        file.as_file().set_permissions(metadata.permissions())?;
    }
    file.as_file().sync_all()?;
    file.persist(&target).map_err(|error| error.error)?;
    // Without this, a power loss can undo the rename. Not every file system supports it.
    fs::File::open(dir).and_then(|dir| dir.sync_all()).ok();
    Ok(())
}

/// Writes an app JSON file, creating the folder if needed.
pub(crate) fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    write_atomic(path, &serde_json::to_vec_pretty(value)?)
}

/// Reads an app JSON file. A missing one becomes the default; so does a corrupted one, and the first
/// corrupted copy is kept as `.bak`.
pub(crate) fn read_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(error) => return Err(error),
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => Ok(value),
        Err(_) => {
            match fs::File::create_new(path.with_extension("json.bak")) {
                Ok(mut backup) => backup.write_all(&bytes)?,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
            Ok(T::default())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn write_atomic_keeps_mode_and_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.sh");
        let link = dir.path().join("link.sh");
        fs::write(&real, "a").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o755)).unwrap();
        symlink(&real, &link).unwrap();

        write_atomic(&link, b"b").unwrap();

        assert_eq!(fs::read_to_string(&real).unwrap(), "b");
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o755);
    }

    #[test]
    fn write_atomic_refuses_read_only_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "a").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();

        let error = write_atomic(&path, b"b").unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read_to_string(&path).unwrap(), "a");
    }

    #[test]
    fn write_atomic_does_not_replace_a_broken_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("link.cs");
        symlink(dir.path().join("sumiu.cs"), &link).unwrap();

        assert!(write_atomic(&link, b"b").is_err());
        assert!(link.is_symlink());
    }

    #[test]
    fn read_json_backs_up_corrupt_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.json");
        fs::write(&path, "{quebrado").unwrap();

        let value: Vec<u8> = read_json(&path).unwrap();

        assert!(value.is_empty());
        let backup = fs::read_to_string(dir.path().join("x.json.bak")).unwrap();
        assert_eq!(backup, "{quebrado");
    }
}
