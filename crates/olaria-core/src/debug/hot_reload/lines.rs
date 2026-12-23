//! Where the lines that did not change went, for the methods that only moved.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use similar::{Algorithm, DiffOp, TextDiff};

/// The sources as they were in the last version the program received.
#[derive(Debug, Default)]
pub struct Sources(HashMap<PathBuf, String>);

const SKIPPED: [&str; 3] = ["bin", "obj", "node_modules"];

impl Sources {
    /// Reads every `.cs` under the folder.
    pub fn read(root: &Path) -> Self {
        let mut found = HashMap::new();
        let mut folders = vec![root.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let (name, path) = (entry.file_name(), entry.path());
                let name = name.to_string_lossy();
                // A link could point to a folder above.
                let kind = entry.file_type().ok();
                if kind.is_some_and(|kind| kind.is_dir()) {
                    if !name.starts_with('.') && !SKIPPED.contains(&name.as_ref()) {
                        folders.push(path);
                    }
                } else if name.ends_with(".cs")
                    && let Ok(text) = std::fs::read_to_string(&path)
                {
                    found.insert(path, text);
                }
            }
        }
        Self(found)
    }

    /// Compares with the disk. Returns what the debugger needs and the names of the files, and
    /// from now on this is the last version.
    pub(super) fn advance(&mut self) -> (Vec<u8>, Vec<String>) {
        let mut moves = Vec::new();
        let mut names = Vec::new();
        for (path, old) in &mut self.0 {
            let Ok(new) = std::fs::read_to_string(path) else { continue };
            if new == *old {
                continue;
            }
            names.push(path.file_name().unwrap_or_default().to_string_lossy().into_owned());
            let found = moved_lines(old, &new);
            if !found.is_empty() {
                moves.push((path.clone(), found));
            }
            *old = new;
        }
        names.sort();
        (encode(&moves), names)
    }
}

/// Pairs of new and old line, 0-based, where each stretch that moved starts. A pair with the same
/// number ends the stretch.
fn moved_lines(old: &str, new: &str) -> Vec<(i32, i32)> {
    let diff = TextDiff::configure().algorithm(Algorithm::Patience).diff_lines(old, new);
    let mut found: Vec<(i32, i32)> = Vec::new();
    for operation in diff.ops() {
        let DiffOp::Equal { old_index, new_index, .. } = *operation else { continue };
        let (Ok(old), Ok(new)) = (i32::try_from(old_index), i32::try_from(new_index)) else {
            continue;
        };
        let is_same = found.last().map_or(0, |(new, old)| new - old) == new - old;
        if !is_same {
            found.push((new, old));
        }
    }
    found
}

/// The file `netcoredbg` reads: for each source its path and the pairs.
fn encode(files: &[(PathBuf, Vec<(i32, i32)>)]) -> Vec<u8> {
    let size = |size: usize| u32::try_from(size).unwrap_or_default().to_le_bytes();
    let mut bytes = size(files.len()).to_vec();
    for (path, moves) in files {
        let path = path.to_string_lossy();
        bytes.extend(size(path.len()));
        bytes.extend(path.as_bytes());
        bytes.extend(size(moves.len()));
        for (new, old) in moves {
            bytes.extend(new.to_le_bytes());
            bytes.extend(old.to_le_bytes());
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretches_that_moved() {
        assert_eq!(moved_lines("a\nb\nc\n", "a\nx\nb\nc\n"), [(2, 1)]);
        // Down and back to the same place.
        assert_eq!(moved_lines("a\nb\nc\nd\n", "a\nx\nb\nd\n"), [(2, 1), (3, 3)]);
        assert!(moved_lines("a\nb\n", "a\nB\n").is_empty());
    }

    #[test]
    fn finds_what_changed_on_the_disk() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("Forno.cs");
        std::fs::create_dir(folder.path().join("obj")).unwrap();
        std::fs::write(folder.path().join("obj/Gerado.cs"), "").unwrap();
        std::fs::write(&file, "a\nb\n").unwrap();
        let mut sources = Sources::read(folder.path());
        assert_eq!(sources.0.len(), 1);
        assert_eq!(sources.advance(), (vec![0; 4], Vec::new()));
        std::fs::write(&file, "x\na\nb\n").unwrap();
        let (bytes, names) = sources.advance();
        assert_eq!(names, ["Forno.cs"]);
        assert_eq!(bytes[..4], [1, 0, 0, 0]);
        assert_eq!(bytes[bytes.len() - 12..], [1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        assert!(sources.advance().1.is_empty());
    }
}
