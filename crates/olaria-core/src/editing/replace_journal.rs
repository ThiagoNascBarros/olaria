//! What undoes the last replacement in closed files.
//!
//! Kept in memory and in `state/replace-journal/<id>/`, so it survives a crash until the solution
//! is closed. A file is restored only if it still holds what the replacement wrote.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{editing::document::hash, support::fs::write_atomic};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    pub path: PathBuf,
    /// The bytes on disk before replacing.
    pub before: Vec<u8>,
    /// Of the bytes the replacement wrote.
    pub after_hash: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplaceJournal {
    pub id: String,
    pub entries: Vec<JournalEntry>,
    /// Replacements made, in open and closed files, for the status bar.
    pub count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UndoReport {
    pub restored: Vec<PathBuf>,
    /// Changed again after the replacement, so left as they are.
    pub changed: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
}

#[derive(Serialize, Deserialize)]
struct Index {
    count: usize,
    entries: Vec<IndexEntry>,
}

#[derive(Serialize, Deserialize)]
struct IndexEntry {
    path: PathBuf,
    after_hash: u64,
}

impl ReplaceJournal {
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into(), ..Self::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Writes the journal under `dir`, replacing an older one with the same id.
    pub fn save(&self, dir: &Path) -> io::Result<()> {
        let folder = dir.join(&self.id);
        fs::create_dir_all(&folder)?;
        for (index, entry) in self.entries.iter().enumerate() {
            write_atomic(&folder.join(format!("{index}.antes")), &entry.before)?;
        }
        let index = Index {
            count: self.count,
            entries: self
                .entries
                .iter()
                .map(|entry| IndexEntry { path: entry.path.clone(), after_hash: entry.after_hash })
                .collect(),
        };
        write_atomic(&folder.join("index.json"), &serde_json::to_vec_pretty(&index)?)
    }

    /// Reads a journal saved by [`ReplaceJournal::save`].
    pub fn load(dir: &Path, id: &str) -> io::Result<Self> {
        let folder = dir.join(id);
        let index: Index = serde_json::from_slice(&fs::read(folder.join("index.json"))?)?;
        let entries = index
            .entries
            .into_iter()
            .enumerate()
            .map(|(at, entry)| {
                let before = fs::read(folder.join(format!("{at}.antes")))?;
                Ok(JournalEntry { path: entry.path, before, after_hash: entry.after_hash })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self { id: id.to_owned(), entries, count: index.count })
    }

    /// Deletes the saved copy, as when the solution closes.
    pub fn discard(dir: &Path, id: &str) {
        fs::remove_dir_all(dir.join(id)).ok();
    }

    /// Restores each file that still has what the replacement wrote.
    pub fn undo(&self) -> UndoReport {
        let mut report = UndoReport::default();
        for entry in &self.entries {
            match fs::read(&entry.path) {
                Ok(bytes) if hash(&bytes) == entry.after_hash => {
                    match write_atomic(&entry.path, &entry.before) {
                        Ok(()) => report.restored.push(entry.path.clone()),
                        Err(error) => report.failed.push((entry.path.clone(), error.to_string())),
                    }
                }
                Ok(_) => report.changed.push(entry.path.clone()),
                Err(error) => report.failed.push((entry.path.clone(), error.to_string())),
            }
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &Path, before: &str, after: &str) -> JournalEntry {
        fs::write(path, after).unwrap();
        JournalEntry {
            path: path.into(),
            before: before.into(),
            after_hash: hash(after.as_bytes()),
        }
    }

    #[test]
    fn undo_restores_untouched_files_and_lists_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (dir.path().join("a"), dir.path().join("b"), dir.path().join("c"));
        let mut journal = ReplaceJournal::new("1");
        journal.entries = vec![entry(&a, "Pedido", "Encomenda"), entry(&b, "Pedido", "Encomenda")];
        journal.entries.push(JournalEntry { path: c.clone(), before: vec![], after_hash: 0 });
        // Edited again after the replacement: must not be overwritten.
        fs::write(&b, "Encomenda mudada").unwrap();

        let report = journal.undo();

        assert_eq!(fs::read_to_string(&a).unwrap(), "Pedido");
        assert_eq!(fs::read_to_string(&b).unwrap(), "Encomenda mudada");
        assert_eq!(report.restored, [a]);
        assert_eq!(report.changed, [b]);
        assert_eq!(report.failed.len(), 1);
    }

    #[test]
    fn saved_journal_comes_back_and_is_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.cs");
        let mut journal = ReplaceJournal::new("42");
        journal.entries = vec![entry(&file, "\u{feff}antes\r\n", "depois")];
        journal.count = 3;
        let store = dir.path().join("replace-journal");

        journal.save(&store).unwrap();
        let loaded = ReplaceJournal::load(&store, "42").unwrap();
        assert_eq!(loaded, journal);

        ReplaceJournal::discard(&store, "42");
        assert!(ReplaceJournal::load(&store, "42").is_err());
    }
}
