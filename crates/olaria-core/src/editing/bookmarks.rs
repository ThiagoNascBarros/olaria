//! Bookmarks: lines marked to come back to, as in Visual Studio's Bookmarks window.
//!
//! They are kept per solution, follow edits and renames, and are walked in the order of the
//! window: by file, then by line, skipping the disabled ones.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{editing::document::hash, files::remap};

/// How far from its old line a bookmark looks for its text when the file changed outside.
const SEARCH_RADIUS: u32 = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: u64,
    /// "Indicador1", or what the user renamed it to.
    pub name: String,
    pub path: PathBuf,
    /// Starting at 0.
    pub line: u32,
    /// Hash of the line's text without the spaces around it, to find it again after a change
    /// made outside the Olaria.
    pub line_hash: u64,
    pub enabled: bool,
    pub folder: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmarks {
    pub items: Vec<Bookmark>,
    pub folders: Vec<String>,
    /// The number of the next default name, "Indicador{n}".
    pub next_index: u32,
}

/// Which way "Próximo" and "Anterior" go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Next,
    Previous,
}

/// The hash a bookmark keeps of its line.
pub fn line_hash(text: &str) -> u64 {
    hash(text.trim().as_bytes())
}

fn line_text(text: &str, line: u32) -> &str {
    text.split('\n').nth(line as usize).unwrap_or_default()
}

impl Bookmarks {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, id: u64) -> Option<&Bookmark> {
        self.items.iter().find(|bookmark| bookmark.id == id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Bookmark> {
        self.items.iter_mut().find(|bookmark| bookmark.id == id)
    }

    pub fn at(&self, path: &Path, line: u32) -> Option<&Bookmark> {
        self.items.iter().find(|bookmark| bookmark.line == line && bookmark.path == path)
    }

    /// Lines of a file with a bookmark, enabled or not.
    pub fn lines_in(&self, path: &Path) -> Vec<(u32, bool)> {
        let mut lines: Vec<_> = self
            .items
            .iter()
            .filter(|bookmark| bookmark.path == path)
            .map(|bookmark| (bookmark.line, bookmark.enabled))
            .collect();
        lines.sort_unstable();
        lines
    }

    /// `Ctrl+K, Ctrl+K`: adds a bookmark to the line, or removes the one there. Returns the new
    /// bookmark's id.
    pub fn toggle(&mut self, path: &Path, line: u32, text: &str) -> Option<u64> {
        if let Some(index) =
            self.items.iter().position(|bookmark| bookmark.line == line && bookmark.path == path)
        {
            self.items.remove(index);
            return None;
        }
        self.next_index += 1;
        let id = self.items.iter().map(|bookmark| bookmark.id).max().unwrap_or(0) + 1;
        self.items.push(Bookmark {
            id,
            name: format!("Indicador{}", self.next_index),
            path: path.to_path_buf(),
            line,
            line_hash: line_hash(line_text(text, line)),
            enabled: true,
            folder: None,
        });
        Some(id)
    }

    pub fn remove(&mut self, id: u64) {
        self.items.retain(|bookmark| bookmark.id != id);
    }

    /// `Ctrl+K, Ctrl+L`: deletes every bookmark and folder. The names start again at 1.
    pub fn clear(&mut self) {
        self.items.clear();
        self.folders.clear();
        self.next_index = 0;
    }

    /// Renames a bookmark. An empty name keeps the old one.
    pub fn rename(&mut self, id: u64, name: &str) {
        let name = name.trim();
        if let Some(bookmark) = self.get_mut(id).filter(|_| !name.is_empty()) {
            bookmark.name = name.to_owned();
        }
    }

    pub fn set_enabled(&mut self, id: u64, enabled: bool) {
        if let Some(bookmark) = self.get_mut(id) {
            bookmark.enabled = enabled;
        }
    }

    /// "Habilitar/desabilitar todos": disables all of them if any is enabled, as in Visual Studio.
    pub fn toggle_all_enabled(&mut self) {
        let enabled = !self.items.iter().any(|bookmark| bookmark.enabled);
        self.items.iter_mut().for_each(|bookmark| bookmark.enabled = enabled);
    }

    /// "Nova pasta": "Pasta1", "Pasta2"… The name is edited in place right after.
    pub fn add_folder(&mut self) -> String {
        let name = (1..)
            .map(|index| format!("Pasta{index}"))
            .find(|name| !self.folders.contains(name))
            .unwrap_or_default();
        self.folders.push(name.clone());
        name
    }

    /// Renames a folder and moves its bookmarks along. Refuses an empty or repeated name.
    pub fn rename_folder(&mut self, from: &str, to: &str) -> bool {
        let to = to.trim();
        if to.is_empty() || (to != from && self.folders.iter().any(|folder| folder == to)) {
            return false;
        }
        let Some(folder) = self.folders.iter_mut().find(|folder| *folder == from) else {
            return false;
        };
        *folder = to.to_owned();
        for bookmark in &mut self.items {
            if bookmark.folder.as_deref() == Some(from) {
                bookmark.folder = Some(to.to_owned());
            }
        }
        true
    }

    /// Deletes a folder and the bookmarks in it, as the window's "Excluir" does.
    pub fn remove_folder(&mut self, name: &str) {
        self.folders.retain(|folder| folder != name);
        self.items.retain(|bookmark| bookmark.folder.as_deref() != Some(name));
    }

    /// Drags a bookmark into a folder, or out of all of them with `None`.
    pub fn move_to_folder(&mut self, id: u64, folder: Option<&str>) {
        let folder = folder.filter(|name| self.folders.iter().any(|known| known == name));
        if let Some(bookmark) = self.get_mut(id) {
            bookmark.folder = folder.map(str::to_owned);
        }
    }

    /// The bookmarks in the order of the window: those outside folders first, then each folder
    /// in turn; inside each group, by file and line.
    pub fn ordered(&self) -> Vec<&Bookmark> {
        let group = |bookmark: &Bookmark| match &bookmark.folder {
            None => 0,
            Some(name) => 1 + self.folders.iter().position(|folder| folder == name).unwrap_or(0),
        };
        let mut items: Vec<_> = self.items.iter().collect();
        items.sort_by(|a, b| (group(a), &a.path, a.line).cmp(&(group(b), &b.path, b.line)));
        items
    }

    /// The bookmark that "Próximo" or "Anterior" goes to from the cursor, going around at the end.
    /// With `folder`, only those in the folder of the bookmark the cursor is on or after.
    pub fn step(
        &self,
        path: &Path,
        line: u32,
        direction: Direction,
        in_folder: bool,
    ) -> Option<&Bookmark> {
        let folder = match in_folder {
            true => Some(self.current_folder(path, line)),
            false => None,
        };
        let mut items: Vec<_> = self
            .items
            .iter()
            .filter(|bookmark| bookmark.enabled)
            .filter(|bookmark| folder.as_ref().is_none_or(|folder| bookmark.folder == *folder))
            .collect();
        items.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        let here = (path, line);
        let found = match direction {
            Direction::Next => {
                items.iter().find(|bookmark| (bookmark.path.as_path(), bookmark.line) > here)
            }
            Direction::Previous => {
                items.iter().rev().find(|bookmark| (bookmark.path.as_path(), bookmark.line) < here)
            }
        };
        let around = match direction {
            Direction::Next => items.first(),
            Direction::Previous => items.last(),
        };
        found.or(around).copied()
    }

    /// The folder of the bookmark on the cursor's line, or of the nearest one before it.
    fn current_folder(&self, path: &Path, line: u32) -> Option<String> {
        let mut items: Vec<_> = self.items.iter().collect();
        items.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        let before = items
            .iter()
            .rev()
            .find(|bookmark| (bookmark.path.as_path(), bookmark.line) <= (path, line));
        before.or(items.first()).and_then(|bookmark| bookmark.folder.clone())
    }

    /// Keeps the bookmarks on their code after an edit replaced `removed` lines at `line` with
    /// `added` ones. A bookmark on a deleted line goes to the line that takes its place.
    pub fn adjust(&mut self, path: &Path, line: u32, removed: u32, added: u32) -> bool {
        let mut moved = false;
        for bookmark in self.items.iter_mut().filter(|bookmark| bookmark.path == path) {
            if bookmark.line <= line {
                continue;
            }
            let new = match bookmark.line < line + removed {
                true => line + added.min(1),
                false => bookmark.line - removed + added,
            };
            moved |= new != bookmark.line;
            bookmark.line = new;
        }
        if moved {
            self.merge_same_line(path);
        }
        moved
    }

    /// Moves the bookmarks of a file to where their code is after an edit, as breakpoints do.
    pub fn follow_edit(&mut self, path: &Path, old: &str, new: &str) -> bool {
        let mut moved = false;
        for bookmark in self.items.iter_mut().filter(|bookmark| bookmark.path == path) {
            let line = crate::debug::breakpoint::line_after_edit(old, new, bookmark.line as usize);
            let line = u32::try_from(line).unwrap_or(bookmark.line);
            moved |= line != bookmark.line;
            bookmark.line = line;
        }
        if moved {
            self.merge_same_line(path);
        }
        moved
    }

    /// Two bookmarks pushed onto the same line become one, as in Visual Studio.
    fn merge_same_line(&mut self, path: &Path) {
        let mut seen = Vec::new();
        self.items.retain(|bookmark| {
            if bookmark.path != path {
                return true;
            }
            let first = !seen.contains(&bookmark.line);
            seen.push(bookmark.line);
            first
        });
    }

    /// Remembers the text of each bookmark's line, after the file was saved.
    pub fn update_hashes(&mut self, path: &Path, text: &str) {
        let lines: Vec<_> = text.split('\n').collect();
        for bookmark in self.items.iter_mut().filter(|bookmark| bookmark.path == path) {
            if let Some(line) = lines.get(bookmark.line as usize) {
                bookmark.line_hash = line_hash(line);
            }
        }
    }

    /// Finds each bookmark's line again in a file that changed outside the Olaria (Git, another
    /// program): the nearest line with the same text within 50 lines; otherwise it stays put.
    pub fn relocate(&mut self, path: &Path, text: &str) -> bool {
        let lines: Vec<_> = text.split('\n').collect();
        let last = lines.len().saturating_sub(1) as u32;
        let mut moved = false;
        for bookmark in self.items.iter_mut().filter(|bookmark| bookmark.path == path) {
            let same = |line: u32| {
                lines.get(line as usize).is_some_and(|text| line_hash(text) == bookmark.line_hash)
            };
            if same(bookmark.line) {
                continue;
            }
            let found = (1..=SEARCH_RADIUS).find_map(|distance| {
                let above = bookmark.line.checked_sub(distance).filter(|line| same(*line));
                above.or(Some(bookmark.line + distance).filter(|line| same(*line)))
            });
            let line = found.unwrap_or(bookmark.line).min(last);
            moved |= line != bookmark.line;
            bookmark.line = line;
        }
        if moved {
            self.merge_same_line(path);
        }
        moved
    }

    /// Follows a renamed or moved file or folder.
    pub fn remap_paths(&mut self, from: &Path, to: &Path) -> bool {
        let mut moved = false;
        for bookmark in &mut self.items {
            if let Some(path) = remap(&bookmark.path, from, to) {
                bookmark.path = path;
                moved = true;
            }
        }
        moved
    }

    /// Forgets the bookmarks of a deleted file or folder.
    pub fn forget_under(&mut self, path: &Path) -> bool {
        let before = self.items.len();
        self.items.retain(|bookmark| !bookmark.path.starts_with(path));
        self.items.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "a\nb\nc\nd\ne\nf";

    fn set(marks: &[(&str, u32)]) -> Bookmarks {
        let mut bookmarks = Bookmarks::default();
        for (path, line) in marks {
            bookmarks.toggle(Path::new(path), *line, TEXT);
        }
        bookmarks
    }

    fn lines(bookmarks: &Bookmarks, path: &str) -> Vec<u32> {
        bookmarks.lines_in(Path::new(path)).into_iter().map(|(line, _)| line).collect()
    }

    #[test]
    fn toggle_adds_then_removes_with_numbered_names() {
        let mut bookmarks = set(&[("/a.cs", 1), ("/a.cs", 3)]);
        let names: Vec<_> = bookmarks.ordered().iter().map(|b| b.name.clone()).collect();
        assert_eq!(names, ["Indicador1", "Indicador2"]);
        assert_eq!(bookmarks.toggle(Path::new("/a.cs"), 1, TEXT), None);
        assert_eq!(lines(&bookmarks, "/a.cs"), [3]);
        bookmarks.toggle(Path::new("/a.cs"), 5, TEXT);
        assert_eq!(bookmarks.at(Path::new("/a.cs"), 5).unwrap().name, "Indicador3");
        bookmarks.clear();
        bookmarks.toggle(Path::new("/a.cs"), 0, TEXT);
        assert_eq!(bookmarks.at(Path::new("/a.cs"), 0).unwrap().name, "Indicador1");
    }

    #[test]
    fn next_and_previous_go_by_file_and_line_around_and_skip_disabled() {
        let mut bookmarks = set(&[("/b.cs", 2), ("/a.cs", 4), ("/a.cs", 1)]);
        let step = |bookmarks: &Bookmarks, path: &str, line, direction| {
            let found = bookmarks.step(Path::new(path), line, direction, false).unwrap();
            (found.path.to_string_lossy().into_owned(), found.line)
        };
        assert_eq!(step(&bookmarks, "/a.cs", 0, Direction::Next), ("/a.cs".into(), 1));
        assert_eq!(step(&bookmarks, "/a.cs", 1, Direction::Next), ("/a.cs".into(), 4));
        assert_eq!(step(&bookmarks, "/a.cs", 4, Direction::Next), ("/b.cs".into(), 2));
        assert_eq!(step(&bookmarks, "/b.cs", 2, Direction::Next), ("/a.cs".into(), 1));
        assert_eq!(step(&bookmarks, "/a.cs", 1, Direction::Previous), ("/b.cs".into(), 2));
        let id = bookmarks.at(Path::new("/a.cs"), 4).unwrap().id;
        bookmarks.set_enabled(id, false);
        assert_eq!(step(&bookmarks, "/a.cs", 1, Direction::Next), ("/b.cs".into(), 2));
        bookmarks.toggle_all_enabled();
        assert!(bookmarks.step(Path::new("/a.cs"), 0, Direction::Next, false).is_none());
    }

    #[test]
    fn next_in_folder_stays_in_the_folder() {
        let mut bookmarks = set(&[("/a.cs", 1), ("/a.cs", 2), ("/a.cs", 3)]);
        let folder = bookmarks.add_folder();
        assert_eq!(folder, "Pasta1");
        for line in [1, 3] {
            let id = bookmarks.at(Path::new("/a.cs"), line).unwrap().id;
            bookmarks.move_to_folder(id, Some(&folder));
        }
        let next = bookmarks.step(Path::new("/a.cs"), 1, Direction::Next, true).unwrap();
        assert_eq!(next.line, 3);
        let next = bookmarks.step(Path::new("/a.cs"), 3, Direction::Next, true).unwrap();
        assert_eq!(next.line, 1);
        // Outside folders first in the window, then the folder.
        let order: Vec<_> = bookmarks.ordered().iter().map(|b| b.line).collect();
        assert_eq!(order, [2, 1, 3]);
        assert!(bookmarks.rename_folder("Pasta1", "Revisar"));
        assert_eq!(bookmarks.at(Path::new("/a.cs"), 3).unwrap().folder.as_deref(), Some("Revisar"));
        assert!(!bookmarks.rename_folder("Revisar", " "));
        bookmarks.remove_folder("Revisar");
        assert_eq!(lines(&bookmarks, "/a.cs"), [2]);
    }

    #[test]
    fn follow_inserted_and_removed_lines() {
        let mut bookmarks = set(&[("/a.cs", 1), ("/a.cs", 4), ("/b.cs", 4)]);
        assert!(bookmarks.adjust(Path::new("/a.cs"), 0, 0, 2));
        assert_eq!(lines(&bookmarks, "/a.cs"), [3, 6]);
        // Deleting the bookmark's line takes it to the line that follows.
        bookmarks.adjust(Path::new("/a.cs"), 2, 2, 0);
        assert_eq!(lines(&bookmarks, "/a.cs"), [2, 4]);
        assert_eq!(lines(&bookmarks, "/b.cs"), [4]);
    }

    #[test]
    fn follow_an_edit_by_text_and_merge_on_the_same_line() {
        let mut bookmarks = set(&[("/a.cs", 2), ("/a.cs", 3)]);
        let new = "a\nb\nd\ne\nf";
        assert!(bookmarks.follow_edit(Path::new("/a.cs"), TEXT, new));
        assert_eq!(lines(&bookmarks, "/a.cs"), [2]);
    }

    #[test]
    fn find_the_line_again_after_a_change_outside() {
        let mut bookmarks = set(&[("/a.cs", 3)]);
        let changed = "x\ny\na\nb\nc\nd\ne\nf";
        assert!(bookmarks.relocate(Path::new("/a.cs"), changed));
        assert_eq!(lines(&bookmarks, "/a.cs"), [5]);
        // Text that is gone keeps the old line.
        assert!(!bookmarks.relocate(Path::new("/a.cs"), "1\n2\n3\n4\n5\n6\n7"));
        assert_eq!(lines(&bookmarks, "/a.cs"), [5]);
    }

    #[test]
    fn renames_and_deletes_follow_the_files() {
        let mut bookmarks = set(&[("/src/a.cs", 1), ("/src/sub/b.cs", 2), ("/c.cs", 0)]);
        assert!(bookmarks.remap_paths(Path::new("/src"), Path::new("/lib")));
        assert_eq!(lines(&bookmarks, "/lib/sub/b.cs"), [2]);
        assert!(bookmarks.forget_under(Path::new("/lib")));
        assert_eq!(bookmarks.items.len(), 1);
    }

    #[test]
    fn rename_keeps_the_old_name_when_empty() {
        let mut bookmarks = set(&[("/a.cs", 1)]);
        let id = bookmarks.items[0].id;
        bookmarks.rename(id, "  Validação ");
        assert_eq!(bookmarks.items[0].name, "Validação");
        bookmarks.rename(id, "");
        assert_eq!(bookmarks.items[0].name, "Validação");
    }

    #[test]
    fn reads_an_old_session_without_bookmarks() {
        let bookmarks: Bookmarks = serde_json::from_str("{}").unwrap();
        assert!(bookmarks.is_empty());
    }
}
