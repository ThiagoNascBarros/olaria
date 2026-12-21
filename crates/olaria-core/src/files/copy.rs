//! Copying files and folders of the tree: "Copiar" and "Colar".

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::ops::FileOpError;

/// Name for a copy in `dest_dir`: the same, if free; otherwise `Nome - Cópia.ext`, then
/// `Nome - Cópia (2).ext`… Only the last dot starts the extension (`site.min - Cópia.css`), and a
/// folder has none.
pub fn copy_name(dest_dir: &Path, original: &str, is_dir: bool) -> String {
    let free = |name: &String| fs::symlink_metadata(dest_dir.join(name)).is_err();
    let original = original.to_owned();
    if free(&original) {
        return original;
    }
    let (stem, extension) = match original.rfind('.') {
        Some(dot) if dot > 0 && !is_dir => original.split_at(dot),
        _ => (original.as_str(), ""),
    };
    (1..)
        .map(|number| match number {
            1 => format!("{stem} - Cópia{extension}"),
            _ => format!("{stem} - Cópia ({number}){extension}"),
        })
        .find(free)
        .unwrap_or_default()
}

/// Whether `child` is `parent` or lies inside it, comparing whole names.
pub fn is_inside(child: &Path, parent: &Path) -> bool {
    child.starts_with(parent)
}

/// Copies a file or folder into `dest_dir`, under [`copy_name`]. A folder is put together in a
/// hidden temporary folder next to the destination and renamed at the end, so a failure leaves
/// nothing behind. `bin` and `obj` next to a `.csproj` stay out, as the tree hides them. Links
/// are copied as links.
pub fn copy_into(source: &Path, dest_dir: &Path) -> Result<PathBuf, FileOpError> {
    let metadata = fs::symlink_metadata(source).map_err(FileOpError::io(source))?;
    if metadata.is_dir() && is_inside(dest_dir, source) {
        return Err(FileOpError::IntoItself);
    }
    let original = source.file_name().map(|name| name.to_string_lossy().into_owned());
    let name = copy_name(dest_dir, &original.unwrap_or_default(), metadata.is_dir());
    let target = dest_dir.join(&name);
    copy_as(source, &target)?;
    Ok(target)
}

/// Copies `source` to `target`, putting it together in a hidden temporary folder next to it and
/// renaming it at the end.
pub(crate) fn copy_as(source: &Path, target: &Path) -> Result<(), FileOpError> {
    let dest_dir = target.parent().unwrap_or(Path::new("."));
    let staging = tempfile::Builder::new()
        .prefix(".olaria-")
        .tempdir_in(dest_dir)
        .map_err(FileOpError::io(dest_dir))?;
    let built = staging.path().join(target.file_name().unwrap_or_default());
    copy_entry(source, &built)?;
    fs::rename(&built, target).map_err(FileOpError::io(target))
}

fn copy_entry(source: &Path, target: &Path) -> Result<(), FileOpError> {
    let metadata = fs::symlink_metadata(source).map_err(FileOpError::io(source))?;
    if metadata.file_type().is_symlink() {
        let link = fs::read_link(source).map_err(FileOpError::io(source))?;
        return std::os::unix::fs::symlink(link, target).map_err(FileOpError::io(target));
    }
    if !metadata.is_dir() {
        // `fs::copy` keeps the permissions.
        return fs::copy(source, target).map(drop).map_err(FileOpError::io(source));
    }
    fs::create_dir(target).map_err(FileOpError::io(target))?;
    let entries: Vec<fs::DirEntry> = fs::read_dir(source)
        .map_err(FileOpError::io(source))?
        .collect::<io::Result<_>>()
        .map_err(FileOpError::io(source))?;
    let is_project = entries.iter().any(|entry| {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        name.ends_with(".csproj") && entry.file_type().is_ok_and(|kind| kind.is_file())
    });
    for entry in entries {
        let name = entry.file_name();
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_project && is_dir && (name == "bin" || name == "obj") {
            continue;
        }
        copy_entry(&entry.path(), &target.join(name))?;
    }
    fs::set_permissions(target, metadata.permissions()).map_err(FileOpError::io(target))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn copy_name_keeps_the_name_or_adds_copia() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        assert_eq!(copy_name(d, "Pedido.cs", false), "Pedido.cs");
        fs::write(d.join("Pedido.cs"), "").unwrap();
        assert_eq!(copy_name(d, "Pedido.cs", false), "Pedido - Cópia.cs");
        fs::write(d.join("Pedido - Cópia.cs"), "").unwrap();
        assert_eq!(copy_name(d, "Pedido.cs", false), "Pedido - Cópia (2).cs");
        fs::write(d.join("site.min.css"), "").unwrap();
        assert_eq!(copy_name(d, "site.min.css", false), "site.min - Cópia.css");
        fs::create_dir(d.join("v1.0")).unwrap();
        assert_eq!(copy_name(d, "v1.0", true), "v1.0 - Cópia");
        fs::write(d.join(".editorconfig"), "").unwrap();
        assert_eq!(copy_name(d, ".editorconfig", false), ".editorconfig - Cópia");
    }

    #[test]
    fn is_inside_compares_whole_names() {
        assert!(is_inside(Path::new("/a/Mod"), Path::new("/a/Mod")));
        assert!(is_inside(Path::new("/a/Mod/Sub"), Path::new("/a/Mod")));
        assert!(!is_inside(Path::new("/a/Modelos"), Path::new("/a/Mod")));
    }

    #[test]
    fn copies_a_file_twice_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Pedido.cs");
        fs::write(&file, "class Pedido {}").unwrap();
        let first = copy_into(&file, dir.path()).unwrap();
        let second = copy_into(&file, dir.path()).unwrap();
        assert_eq!(first, dir.path().join("Pedido - Cópia.cs"));
        assert_eq!(second, dir.path().join("Pedido - Cópia (2).cs"));
        assert_eq!(fs::read_to_string(second).unwrap(), "class Pedido {}");
        let hidden = fs::read_dir(dir.path()).unwrap().flatten();
        assert!(hidden.into_iter().all(|e| !e.file_name().to_string_lossy().starts_with('.')));
    }

    #[test]
    fn copies_a_project_folder_without_bin_and_obj_keeping_links_and_modes() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("Loja");
        fs::create_dir_all(project.join("bin/Debug")).unwrap();
        fs::create_dir_all(project.join("obj")).unwrap();
        fs::create_dir_all(project.join("Modelos/bin")).unwrap();
        fs::write(project.join("Loja.csproj"), "<Project />").unwrap();
        fs::write(project.join("Modelos/Pedido.cs"), "").unwrap();
        fs::write(project.join("run.sh"), "#!/bin/sh").unwrap();
        fs::set_permissions(project.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("Modelos/Pedido.cs", project.join("atalho.cs")).unwrap();
        let other = dir.path().join("Outra");
        fs::create_dir(&other).unwrap();

        let copy = copy_into(&project, &other).unwrap();
        assert_eq!(copy, other.join("Loja"));
        assert!(copy.join("Modelos/Pedido.cs").is_file());
        assert!(!copy.join("bin").exists() && !copy.join("obj").exists());
        assert!(copy.join("Modelos/bin").is_dir(), "só ao lado do .csproj");
        let mode = fs::metadata(copy.join("run.sh")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        assert_eq!(fs::read_link(copy.join("atalho.cs")).unwrap(), Path::new("Modelos/Pedido.cs"));
    }

    #[test]
    fn a_folder_cannot_go_inside_itself() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Modelos");
        fs::create_dir_all(folder.join("Sub")).unwrap();
        let error = copy_into(&folder, &folder.join("Sub")).unwrap_err();
        assert_eq!(error.to_string(), "Não é possível colar uma pasta dentro dela mesma.");
        assert!(!folder.join("Sub/Modelos").exists());
    }

    #[test]
    fn a_failure_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Modelos");
        fs::create_dir(&folder).unwrap();
        let locked = folder.join("Segredo.cs");
        fs::write(&locked, "").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let dest = dir.path().join("Destino");
        fs::create_dir(&dest).unwrap();
        // Root reads anything: then there is no failure to check.
        if fs::read(&locked).is_ok() {
            return;
        }
        assert!(copy_into(&folder, &dest).is_err());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    }
}
