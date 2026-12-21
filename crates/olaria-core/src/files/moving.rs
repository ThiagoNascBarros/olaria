//! Moving files and folders of the tree: "Recortar" and "Colar".

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::{
    copy::{copy_as, copy_name, is_inside},
    ops::FileOpError,
    trash::{Trash, TrashOutcome},
};

/// What pasting a cut item into a folder would do.
#[derive(Debug)]
pub enum MovePlan {
    /// The item is already there: nothing to do.
    Noop,
    /// Free to move, to this path.
    Move { to: PathBuf },
    /// Something with the same name is there: ask what to do.
    Conflict { existing: PathBuf },
    /// It cannot go there.
    Invalid(FileOpError),
}

/// The answer to a name conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    /// The item already there goes to the trash.
    Replace,
    /// The moved item gets a free name, like a copy.
    KeepBoth,
}

/// Plans moving `source` into `dest_dir`.
pub fn plan_move(source: &Path, dest_dir: &Path) -> MovePlan {
    if source.parent() == Some(dest_dir) {
        return MovePlan::Noop;
    }
    if !dest_dir.is_dir() {
        return MovePlan::Invalid(FileOpError::NotAFolder(dest_dir.to_path_buf()));
    }
    if source.is_dir() && is_inside(dest_dir, source) {
        return MovePlan::Invalid(FileOpError::IntoItself);
    }
    let to = dest_dir.join(source.file_name().unwrap_or_default());
    if fs::symlink_metadata(&to).is_ok() {
        return MovePlan::Conflict { existing: to };
    }
    MovePlan::Move { to }
}

/// Moves `source` into `dest_dir` and returns where it ended up. Without a `choice`, a name
/// conflict fails. Between file systems the item is copied first and the source is deleted only
/// after the copy is complete; `bin` and `obj` of a project stay behind, as in a copy.
pub fn move_to(
    source: &Path,
    dest_dir: &Path,
    choice: Option<ConflictChoice>,
    trash: &Trash,
) -> Result<PathBuf, FileOpError> {
    move_with(source, dest_dir, choice, trash, |from, to| fs::rename(from, to))
}

fn move_with(
    source: &Path,
    dest_dir: &Path,
    choice: Option<ConflictChoice>,
    trash: &Trash,
    rename: impl Fn(&Path, &Path) -> io::Result<()>,
) -> Result<PathBuf, FileOpError> {
    let mut target = match plan_move(source, dest_dir) {
        MovePlan::Noop => return Ok(source.to_path_buf()),
        MovePlan::Invalid(error) => return Err(error),
        MovePlan::Move { to } => to,
        MovePlan::Conflict { existing } => existing,
    };
    let name = target.file_name().map(|name| name.to_string_lossy().into_owned());
    let name = name.unwrap_or_default();
    let mut replaced = None;
    if fs::symlink_metadata(&target).is_ok() {
        match choice {
            None => return Err(FileOpError::Exists(name)),
            Some(ConflictChoice::Replace) => {
                if !trash.same_disk(dest_dir) {
                    return Err(FileOpError::NoTrash(name));
                }
                replaced = Some(stage(&target, dest_dir)?);
            }
            Some(ConflictChoice::KeepBoth) => {
                target = dest_dir.join(copy_name(dest_dir, &name, source.is_dir()));
            }
        }
    }
    if let Err(error) = transfer(source, &target, &rename) {
        // Nothing moved: the replaced item goes back to where it was.
        if let Some((stage_dir, staged)) = &replaced {
            fs::rename(staged, &target).ok();
            fs::remove_dir(stage_dir).ok();
        }
        return Err(error);
    }
    if let Some((stage_dir, staged)) = replaced {
        match trash.put(&staged)? {
            TrashOutcome::Trashed(_) => {}
            TrashOutcome::OtherFilesystem => return Err(FileOpError::NoTrash(name)),
        }
        fs::remove_dir(&stage_dir).map_err(FileOpError::io(&stage_dir))?;
    }
    Ok(target)
}

/// Moves the item at `from` to `to`, copying and deleting between file systems.
fn transfer(
    from: &Path,
    to: &Path,
    rename: &impl Fn(&Path, &Path) -> io::Result<()>,
) -> Result<(), FileOpError> {
    match rename(from, to) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            copy_as(from, to)?;
            let metadata = fs::symlink_metadata(from).map_err(FileOpError::io(from))?;
            let removed =
                if metadata.is_dir() { fs::remove_dir_all(from) } else { fs::remove_file(from) };
            removed.map_err(FileOpError::io(from))
        }
        Err(error) => Err(FileOpError::io(from)(error)),
    }
}

/// Moves the item already at `target` into a new hidden folder in `dest_dir`, so it can come
/// back if the move fails. Returns the folder and the staged item.
fn stage(target: &Path, dest_dir: &Path) -> Result<(PathBuf, PathBuf), FileOpError> {
    let name = target.file_name().unwrap_or_default();
    for number in 0.. {
        let stage_dir = dest_dir.join(format!(".olaria-substituir-{number}"));
        match fs::create_dir(&stage_dir) {
            Ok(()) => {
                let staged = stage_dir.join(name);
                if let Err(error) = fs::rename(target, &staged) {
                    fs::remove_dir(&stage_dir).ok();
                    return Err(FileOpError::io(target)(error));
                }
                return Ok((stage_dir, staged));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(FileOpError::io(&stage_dir)(error)),
        }
    }
    unreachable!("there is always a free name")
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    struct Tree {
        _dir: tempfile::TempDir,
        root: PathBuf,
        trash: Trash,
    }

    fn tree() -> Tree {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Loja");
        fs::create_dir_all(root.join("Modelos/Sub")).unwrap();
        fs::create_dir_all(root.join("Servicos")).unwrap();
        fs::write(root.join("Modelos/Pedido.cs"), "class Pedido {}").unwrap();
        let trash = Trash::new(dir.path().join("Trash"));
        Tree { _dir: dir, root, trash }
    }

    fn cross_devices(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::CrossesDevices.into())
    }

    #[test]
    fn plans_each_case() {
        let t = tree();
        let file = t.root.join("Modelos/Pedido.cs");
        assert!(matches!(plan_move(&file, &t.root.join("Modelos")), MovePlan::Noop));
        let to = t.root.join("Servicos/Pedido.cs");
        assert!(
            matches!(plan_move(&file, &t.root.join("Servicos")), MovePlan::Move { to: p } if p == to)
        );
        let folder = t.root.join("Modelos");
        let invalid = plan_move(&folder, &folder.join("Sub"));
        assert!(matches!(invalid, MovePlan::Invalid(FileOpError::IntoItself)));
        assert!(matches!(plan_move(&folder, &folder), MovePlan::Invalid(_)));
        fs::write(&to, "").unwrap();
        let conflict = plan_move(&file, &t.root.join("Servicos"));
        assert!(matches!(conflict, MovePlan::Conflict { existing } if existing == to));
        // A destination that is not a folder is refused here, in the background, not in the UI.
        let not_folder = plan_move(&to, &file);
        assert!(matches!(not_folder, MovePlan::Invalid(FileOpError::NotAFolder(p)) if p == file));
        let gone = plan_move(&to, &t.root.join("Sumiu"));
        assert!(matches!(gone, MovePlan::Invalid(FileOpError::NotAFolder(_))));
    }

    #[test]
    fn moves_a_file_and_a_folder() {
        let t = tree();
        let file = t.root.join("Modelos/Pedido.cs");
        let moved = move_to(&file, &t.root.join("Servicos"), None, &t.trash).unwrap();
        assert_eq!(moved, t.root.join("Servicos/Pedido.cs"));
        assert!(!file.exists());
        assert_eq!(fs::read_to_string(&moved).unwrap(), "class Pedido {}");
        let folder = t.root.join("Modelos");
        let moved = move_to(&folder, &t.root.join("Servicos"), None, &t.trash).unwrap();
        assert!(moved.join("Sub").is_dir() && !folder.exists());
    }

    #[test]
    fn same_place_is_a_no_op_and_a_conflict_needs_a_choice() {
        let t = tree();
        let file = t.root.join("Modelos/Pedido.cs");
        assert_eq!(move_to(&file, &t.root.join("Modelos"), None, &t.trash).unwrap(), file);
        fs::write(t.root.join("Servicos/Pedido.cs"), "outro").unwrap();
        let error = move_to(&file, &t.root.join("Servicos"), None, &t.trash).unwrap_err();
        assert_eq!(error.to_string(), "Já existe Pedido.cs aqui.");
        assert!(file.exists());
    }

    #[test]
    fn replace_sends_the_existing_item_to_the_trash() {
        let t = tree();
        let file = t.root.join("Modelos/Pedido.cs");
        let existing = t.root.join("Servicos/Pedido.cs");
        fs::write(&existing, "outro").unwrap();
        let replace = Some(ConflictChoice::Replace);
        let moved = move_to(&file, &t.root.join("Servicos"), replace, &t.trash).unwrap();
        assert_eq!(moved, existing);
        assert_eq!(fs::read_to_string(&moved).unwrap(), "class Pedido {}");
        let trashed = t.trash.dir().join("files/Pedido.cs");
        assert_eq!(fs::read_to_string(trashed).unwrap(), "outro");
    }

    #[test]
    fn keep_both_gives_the_moved_item_a_copy_name() {
        let t = tree();
        let file = t.root.join("Modelos/Pedido.cs");
        let existing = t.root.join("Servicos/Pedido.cs");
        fs::write(&existing, "outro").unwrap();
        let keep = Some(ConflictChoice::KeepBoth);
        let moved = move_to(&file, &t.root.join("Servicos"), keep, &t.trash).unwrap();
        assert_eq!(moved, t.root.join("Servicos/Pedido - Cópia.cs"));
        assert_eq!(fs::read_to_string(existing).unwrap(), "outro");
        assert!(!file.exists());
    }

    #[test]
    fn between_file_systems_copies_then_deletes_the_source() {
        let t = tree();
        let folder = t.root.join("Modelos");
        let dest = t.root.join("Servicos");
        let moved = move_with(&folder, &dest, None, &t.trash, cross_devices).unwrap();
        assert_eq!(moved, dest.join("Modelos"));
        assert!(moved.join("Pedido.cs").is_file() && moved.join("Sub").is_dir());
        assert!(!folder.exists());
        let hidden = fs::read_dir(&dest).unwrap().flatten();
        assert!(hidden.into_iter().all(|e| !e.file_name().to_string_lossy().starts_with('.')));
    }

    #[test]
    fn a_failed_copy_keeps_the_source() {
        let t = tree();
        let folder = t.root.join("Modelos");
        let locked = folder.join("Segredo.cs");
        fs::write(&locked, "").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads anything: then there is no failure to check.
        if fs::read(&locked).is_ok() {
            return;
        }
        let dest = t.root.join("Servicos");
        assert!(move_with(&folder, &dest, None, &t.trash, cross_devices).is_err());
        assert!(folder.join("Pedido.cs").is_file());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    }

    fn denied(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }

    #[test]
    fn a_failed_move_after_replace_gives_the_existing_item_back() {
        let t = tree();
        let file = t.root.join("Modelos/Pedido.cs");
        let existing = t.root.join("Servicos/Pedido.cs");
        fs::write(&existing, "outro").unwrap();
        let replace = Some(ConflictChoice::Replace);
        let dest = t.root.join("Servicos");
        assert!(move_with(&file, &dest, replace, &t.trash, denied).is_err());
        assert_eq!(fs::read_to_string(&existing).unwrap(), "outro");
        assert_eq!(fs::read_to_string(&file).unwrap(), "class Pedido {}");
        assert!(!t.trash.dir().join("files/Pedido.cs").exists());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 1, "sem pasta de transição");
    }
}
