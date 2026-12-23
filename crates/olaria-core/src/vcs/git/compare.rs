//! Comparing two files that Git may know nothing about (OLARIA-040), with `git diff --no-index`,
//! which gives the same patch format as the rest of the differences.

use std::{ffi::OsString, path::Path};

use super::{GitError, command, diff_arguments, message, spawn_error};

/// Files bigger than this are not compared, as in the search.
pub const MAX_COMPARE_SIZE: usize = 10 * 1024 * 1024;

/// One side of a comparison: a file and, when its tab has unsaved changes, the text being edited.
#[derive(Debug, Clone, Copy)]
pub struct Side<'a> {
    pub path: &'a Path,
    pub text: Option<&'a str>,
}

/// What comparing gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Comparison {
    /// The patch, empty when the files are the same.
    Patch(String),
    /// A binary or too large file: nothing to show line by line.
    NotText(String),
}

fn read_side(side: &Side) -> Result<Result<String, String>, GitError> {
    let name = side.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let bytes = match side.text {
        Some(text) => text.as_bytes().to_vec(),
        None => std::fs::read(side.path)?,
    };
    if bytes.len() > MAX_COMPARE_SIZE {
        return Ok(Err(format!("{name} tem mais de 10 MB e não é comparado linha a linha.")));
    }
    Ok(match crate::editing::document::decode_text(&bytes) {
        Some(text) => Ok(text),
        None => Err(format!("{name} é um arquivo binário e não é comparado linha a linha.")),
    })
}

/// Compares `left` with `right`. With `ignore_space`, changes only in spaces do not count.
pub fn compare_files(left: Side, right: Side, ignore_space: bool) -> Result<Comparison, GitError> {
    let left_text = match read_side(&left)? {
        Ok(text) => text,
        Err(notice) => return Ok(Comparison::NotText(notice)),
    };
    let right_text = match read_side(&right)? {
        Ok(text) => text,
        Err(notice) => return Ok(Comparison::NotText(notice)),
    };
    // Copies under fixed folders, so the patch names the files and not the temporary folder;
    // the text in UTF-8 also lets files in other encodings be compared.
    let dir = tempfile::tempdir()?;
    let mut files = Vec::new();
    for (folder, side, text) in [("esquerda", &left, &left_text), ("direita", &right, &right_text)]
    {
        let name = side.path.file_name().unwrap_or_default();
        std::fs::create_dir(dir.path().join(folder))?;
        let file = Path::new(folder).join(name);
        std::fs::write(dir.path().join(&file), text)?;
        files.push(OsString::from(file));
    }
    let mut arguments = diff_arguments(&["diff", "--no-index"]);
    if ignore_space {
        arguments.push("--ignore-all-space".into());
    }
    arguments.push("--".into());
    arguments.extend(files);
    let output = command(dir.path()).args(arguments).output().map_err(spawn_error)?;
    match output.status.code() {
        Some(0 | 1) => Ok(Comparison::Patch(String::from_utf8_lossy(&output.stdout).into_owned())),
        _ => Err(GitError::Failed(message(&output))),
    }
}

/// How many blocks of changed lines a patch has: "3 diferenças", as Visual Studio counts them.
pub fn count_changes(patch: &str) -> usize {
    let mut count = 0;
    let mut in_change = false;
    let mut in_hunk = false;
    for line in patch.lines() {
        if line.starts_with("@@") {
            in_hunk = true;
            in_change = false;
            continue;
        }
        if !in_hunk {
            continue;
        }
        let changed = (line.starts_with('+') || line.starts_with('-'))
            && !line.starts_with("+++")
            && !line.starts_with("---");
        if changed && !in_change {
            count += 1;
        }
        in_change = changed;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(path: &Path) -> Side<'_> {
        Side { path, text: None }
    }

    #[test]
    fn compares_files_outside_a_repository() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("Pedido.cs"), dir.path().join("PedidoV2.cs"));
        std::fs::write(&a, "um\ndois\ntrês\nquatro\ncinco\nseis\nsete\noito\nnove\n").unwrap();
        std::fs::write(&b, "um\nDOIS\ntrês\nquatro\ncinco\nseis\nsete\noito\nnove\ndez\n").unwrap();
        let Comparison::Patch(patch) = compare_files(side(&a), side(&b), false).unwrap() else {
            panic!("deveria comparar");
        };
        assert!(patch.contains("-dois\n+DOIS"), "{patch}");
        assert!(patch.contains("a/esquerda/Pedido.cs"), "{patch}");
        assert_eq!(count_changes(&patch), 2);
        // The same file: no differences.
        let same = compare_files(side(&a), side(&a), false).unwrap();
        assert_eq!(same, Comparison::Patch(String::new()));
    }

    #[test]
    fn unsaved_text_and_spaces() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.cs"), dir.path().join("b.cs"));
        std::fs::write(&a, "int x = 1;\n").unwrap();
        std::fs::write(&b, "int  x = 1;\n").unwrap();
        let Comparison::Patch(patch) = compare_files(side(&a), side(&b), false).unwrap() else {
            panic!();
        };
        assert_eq!(count_changes(&patch), 1);
        let ignored = compare_files(side(&a), side(&b), true).unwrap();
        assert_eq!(ignored, Comparison::Patch(String::new()));
        let edited = Side { path: &a, text: Some("int  x = 1;\n") };
        assert_eq!(
            compare_files(edited, side(&b), false).unwrap(),
            Comparison::Patch(String::new())
        );
    }

    #[test]
    fn binary_files_give_a_notice() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("logo.png"), dir.path().join("b.txt"));
        std::fs::write(&a, [0u8, 159, 146, 150, 0, 1]).unwrap();
        std::fs::write(&b, "texto").unwrap();
        let Comparison::NotText(notice) = compare_files(side(&a), side(&b), false).unwrap() else {
            panic!();
        };
        assert_eq!(notice, "logo.png é um arquivo binário e não é comparado linha a linha.");
    }
}
