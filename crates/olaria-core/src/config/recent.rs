//! Recently opened projects.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use jiff::{Timestamp, Zoned};
use serde::{Deserialize, Serialize};

use crate::support::fs::{read_json, write_json};

const MAX_UNPINNED: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentEntry {
    pub path: PathBuf,
    pub opened: Timestamp,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecentGroup {
    Pinned,
    Today,
    Yesterday,
    LastWeek,
    LastMonth,
    Older,
}

impl RecentGroup {
    const ALL: [Self; 6] =
        [Self::Pinned, Self::Today, Self::Yesterday, Self::LastWeek, Self::LastMonth, Self::Older];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pinned => "Fixados",
            Self::Today => "Hoje",
            Self::Yesterday => "Ontem",
            Self::LastWeek => "Últimos 7 dias",
            Self::LastMonth => "Últimos 30 dias",
            Self::Older => "Mais antigos",
        }
    }

    fn of(entry: &RecentEntry, now: &Zoned) -> Self {
        if entry.pinned {
            return Self::Pinned;
        }
        let opened = entry.opened.to_zoned(now.time_zone().clone()).date();
        match opened.duration_until(now.date()).as_hours() / 24 {
            ..=0 => Self::Today,
            1 => Self::Yesterday,
            2..=7 => Self::LastWeek,
            8..=30 => Self::LastMonth,
            _ => Self::Older,
        }
    }
}

/// List stored on disk.
///
/// Clones share a lock, so concurrent changes in the same process are not lost.
#[derive(Debug, Clone)]
pub struct RecentStore {
    file: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl RecentStore {
    pub fn new(file: impl Into<PathBuf>) -> Self {
        Self { file: file.into(), lock: Arc::default() }
    }

    /// From most recent to oldest.
    pub fn list(&self) -> io::Result<Vec<RecentEntry>> {
        read_json(&self.file)
    }

    /// Records that `path` was opened now, keeping the pinned mark.
    pub fn touch(&self, path: &Path, now: Timestamp) -> io::Result<()> {
        self.update(|entries| {
            let pinned = entries.iter().any(|entry| entry.path == path && entry.pinned);
            entries.retain(|entry| entry.path != path);
            entries.push(RecentEntry { path: path.to_path_buf(), opened: now, pinned });
        })
    }

    pub fn set_pinned(&self, path: &Path, pinned: bool) -> io::Result<()> {
        self.update(|entries| {
            for entry in entries.iter_mut().filter(|entry| entry.path == path) {
                entry.pinned = pinned;
            }
        })
    }

    /// After renaming the solution file: the entry keeps its date and pin under the new path.
    pub fn replace(&self, old: &Path, new: &Path) -> io::Result<()> {
        self.update(|entries| {
            entries.retain(|entry| entry.path != new);
            for entry in entries.iter_mut().filter(|entry| entry.path == old) {
                entry.path = new.to_path_buf();
            }
        })
    }

    pub fn remove(&self, path: &Path) -> io::Result<()> {
        self.update(|entries| entries.retain(|entry| entry.path != path))
    }

    fn update(&self, change: impl FnOnce(&mut Vec<RecentEntry>)) -> io::Result<()> {
        // The lock protects no in-memory data, so an earlier panic does not invalidate it.
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = self.list()?;
        change(&mut entries);
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.opened));
        let mut unpinned = 0;
        entries.retain(|entry| {
            unpinned += usize::from(!entry.pinned);
            entry.pinned || unpinned <= MAX_UNPINNED
        });
        write_json(&self.file, &entries)
    }
}

/// Splits the items by period, in the order they appear on screen. Empty groups are omitted.
pub fn group<'a>(
    entries: &'a [RecentEntry],
    now: &Zoned,
) -> Vec<(RecentGroup, Vec<&'a RecentEntry>)> {
    RecentGroup::ALL
        .into_iter()
        .map(|group| {
            let members = entries.iter().filter(|entry| RecentGroup::of(entry, now) == group);
            (group, members.collect::<Vec<_>>())
        })
        .filter(|(_, members)| !members.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn store() -> (tempfile::TempDir, RecentStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = RecentStore::new(dir.path().join("sub/recent.json"));
        (dir, store)
    }

    #[test]
    fn replace_keeps_date_and_pin_under_the_new_path() {
        let (_dir, store) = store();
        store.touch(Path::new("/p/Loja.slnx"), at("2026-01-01T00:00:00Z")).unwrap();
        store.set_pinned(Path::new("/p/Loja.slnx"), true).unwrap();
        store.touch(Path::new("/p/Outra.slnx"), at("2026-01-02T00:00:00Z")).unwrap();
        store.replace(Path::new("/p/Loja.slnx"), Path::new("/p/Mercado.slnx")).unwrap();

        let entries = store.list().unwrap();
        let summary: Vec<_> =
            entries.iter().map(|e| (e.path.to_str().unwrap(), e.pinned)).collect();
        assert_eq!(summary, [("/p/Outra.slnx", false), ("/p/Mercado.slnx", true)]);
        assert_eq!(entries[1].opened, at("2026-01-01T00:00:00Z"));
    }

    #[test]
    fn touch_moves_to_top_and_keeps_pin() {
        let (_dir, store) = store();
        store.touch(Path::new("/a"), at("2026-01-01T00:00:00Z")).unwrap();
        store.set_pinned(Path::new("/a"), true).unwrap();
        store.touch(Path::new("/b"), at("2026-01-02T00:00:00Z")).unwrap();
        store.touch(Path::new("/a"), at("2026-01-03T00:00:00Z")).unwrap();

        let entries = store.list().unwrap();
        let summary: Vec<_> =
            entries.iter().map(|e| (e.path.to_str().unwrap(), e.pinned)).collect();
        assert_eq!(summary, [("/a", true), ("/b", false)]);
    }

    #[test]
    fn old_unpinned_entries_are_dropped_but_pinned_stay() {
        let (_dir, store) = store();
        store.touch(Path::new("/fixo"), at("2020-01-01T00:00:00Z")).unwrap();
        store.set_pinned(Path::new("/fixo"), true).unwrap();
        for n in 0..40 {
            let when = at("2026-01-01T00:00:00Z") + jiff::SignedDuration::from_mins(n);
            store.touch(Path::new(&format!("/p{n}")), when).unwrap();
        }
        let entries = store.list().unwrap();
        assert_eq!(entries.len(), MAX_UNPINNED + 1);
        assert_eq!(entries.last().unwrap().path, Path::new("/fixo"));
    }

    #[test]
    fn simultaneous_changes_are_all_kept() {
        let (_dir, store) = store();
        std::thread::scope(|scope| {
            for n in 0..20 {
                let store = store.clone();
                scope.spawn(move || {
                    store.touch(Path::new(&format!("/p{n}")), Timestamp::now()).unwrap();
                });
            }
        });
        assert_eq!(store.list().unwrap().len(), 20);
    }

    #[test]
    fn groups_follow_the_local_calendar() {
        // 00:30 in São Paulo: something opened an hour earlier is already "Ontem" (Yesterday).
        let now = at("2026-12-15T03:30:00Z").in_tz("America/Sao_Paulo").unwrap();
        let entry = |when: &str| RecentEntry { path: when.into(), opened: at(when), pinned: false };
        let entries = [
            entry("2026-12-15T03:10:00Z"),
            entry("2026-12-15T02:30:00Z"),
            entry("2026-12-08T12:00:00Z"),
            entry("2026-11-20T12:00:00Z"),
            entry("2025-01-01T00:00:00Z"),
        ];
        let labels: Vec<_> = group(&entries, &now).iter().map(|(g, _)| g.label()).collect();
        assert_eq!(labels, ["Hoje", "Ontem", "Últimos 7 dias", "Últimos 30 dias", "Mais antigos"]);
    }
}
