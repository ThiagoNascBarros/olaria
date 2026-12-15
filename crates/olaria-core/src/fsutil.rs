use std::{
    fs,
    io::{self, Write},
    path::Path,
};

/// Grava em um arquivo temporário vizinho e renomeia, para nunca deixar um arquivo pela metade.
/// Mantém as permissões do arquivo existente e escreve no destino de um link simbólico.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = match fs::canonicalize(path) {
        Ok(real) => real,
        // Renomear por cima de um link quebrado o trocaria por um arquivo comum.
        Err(error) if error.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            path.to_path_buf()
        }
        Err(error) => return Err(error),
    };
    let dir = target.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));

    let mut file = tempfile::Builder::new()
        .prefix(".olaria-")
        .permissions(new_file_permissions())
        .tempfile_in(dir)?;
    file.write_all(bytes)?;
    if let Ok(metadata) = fs::metadata(&target) {
        // Renomear por cima ignoraria o "somente leitura" do arquivo original.
        if metadata.permissions().readonly() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        file.as_file().set_permissions(metadata.permissions())?;
    }
    file.as_file().sync_all()?;
    file.persist(&target).map_err(|error| error.error)?;
    // Sem isto, uma queda de energia pode desfazer a renomeação. Nem todo sistema de arquivos aceita.
    fs::File::open(dir).and_then(|dir| dir.sync_all()).ok();
    Ok(())
}

/// O `tempfile` cria com 0600; aqui fica o padrão comum, ainda sujeito ao umask do usuário.
fn new_file_permissions() -> fs::Permissions {
    use std::os::unix::fs::PermissionsExt;
    fs::Permissions::from_mode(0o644)
}

/// Grava um JSON do app, criando a pasta se preciso.
pub(crate) fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    write_atomic(path, &serde_json::to_vec_pretty(value)?)
}

/// Lê um JSON do app. Ausente vira o padrão; corrompido também, e a primeira cópia
/// corrompida fica guardada como `.bak`.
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
