//! "Modelos de projeto recentes": up to ten, pinned first.

use std::{
    io,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::support::fs::{read_json, write_json};

pub const MAX_RECENT: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentTemplate {
    pub identity: String,
    pub used: Timestamp,
    #[serde(default)]
    pub pinned: bool,
}

/// List stored in `state/recent-templates.json`. Clones share a lock.
#[derive(Debug, Clone)]
pub struct RecentTemplates {
    file: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl RecentTemplates {
    pub fn new(file: impl Into<PathBuf>) -> Self {
        Self { file: file.into(), lock: Arc::default() }
    }

    /// Pinned first, then from the most recent.
    pub fn list(&self) -> io::Result<Vec<RecentTemplate>> {
        read_json(&self.file)
    }

    /// Records that the template was used now, keeping the pin.
    pub fn touch(&self, identity: &str, now: Timestamp) -> io::Result<()> {
        self.update(|items| {
            let pinned = items.iter().any(|item| item.identity == identity && item.pinned);
            items.retain(|item| item.identity != identity);
            items.push(RecentTemplate { identity: identity.into(), used: now, pinned });
        })
    }

    pub fn set_pinned(&self, identity: &str, pinned: bool) -> io::Result<()> {
        self.update(|items| {
            for item in items.iter_mut().filter(|item| item.identity == identity) {
                item.pinned = pinned;
            }
        })
    }

    pub fn remove(&self, identity: &str) -> io::Result<()> {
        self.update(|items| items.retain(|item| item.identity != identity))
    }

    fn update(&self, change: impl FnOnce(&mut Vec<RecentTemplate>)) -> io::Result<()> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut items = self.list()?;
        change(&mut items);
        items.sort_by_key(|item| (!item.pinned, std::cmp::Reverse(item.used)));
        // Pinned items are never dropped; the others fill what is left of the ten.
        let pinned = items.iter().filter(|item| item.pinned).count();
        let mut kept = 0;
        items.retain(|item| {
            kept += usize::from(!item.pinned);
            item.pinned || pinned + kept <= MAX_RECENT
        });
        write_json(&self.file, &items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(seconds).unwrap()
    }

    fn ids(store: &RecentTemplates) -> Vec<String> {
        store.list().unwrap().into_iter().map(|item| item.identity).collect()
    }

    #[test]
    fn keeps_ten_with_pinned_first_and_survives_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state/recent-templates.json");
        let store = RecentTemplates::new(&file);
        assert!(store.list().unwrap().is_empty());
        for n in 0..12 {
            store.touch(&format!("t{n}"), at(n)).unwrap();
        }
        assert_eq!(ids(&store).len(), MAX_RECENT);
        assert_eq!(ids(&store)[0], "t11");
        store.set_pinned("t2", true).unwrap();
        store.touch("t5", at(100)).unwrap();

        let reopened = RecentTemplates::new(&file);
        let list = ids(&reopened);
        assert_eq!(list[0], "t2");
        assert_eq!(list[1], "t5");
        assert_eq!(list.len(), MAX_RECENT);
        assert!(reopened.list().unwrap()[0].pinned);
    }

    #[test]
    fn touching_keeps_the_pin_and_remove_forgets() {
        let dir = tempfile::tempdir().unwrap();
        let store = RecentTemplates::new(dir.path().join("r.json"));
        store.touch("a", at(1)).unwrap();
        store.touch("b", at(2)).unwrap();
        store.set_pinned("a", true).unwrap();
        store.touch("a", at(3)).unwrap();
        assert!(store.list().unwrap()[0].pinned);
        store.remove("a").unwrap();
        assert_eq!(ids(&store), ["b"]);
    }
}
