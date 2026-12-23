//! Navigate backward and forward: the places the cursor jumped from, as in Visual Studio.

use std::path::{Path, PathBuf};

/// Most places kept in each direction.
const LIMIT: usize = 100;
/// Most recent files kept for the `r:` filter.
const RECENT_LIMIT: usize = 50;
/// A jump of this many lines in the same file counts as a navigation.
pub const LONG_JUMP: u32 = 10;

/// A file and a position in it, starting at 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub path: PathBuf,
    pub line: u32,
    pub column: u32,
}

impl Place {
    pub fn new(path: impl Into<PathBuf>, line: u32, column: u32) -> Self {
        Self { path: path.into(), line, column }
    }

    /// Text of the history list, like "PedidoServico.cs: 42" (line starting at 1).
    pub fn label(&self) -> String {
        let name = self.path.file_name().unwrap_or(self.path.as_os_str()).to_string_lossy();
        format!("{name}: {}", self.line + 1)
    }

    fn same_line(&self, other: &Self) -> bool {
        self.path == other.path && self.line == other.line
    }
}

#[derive(Debug, Clone, Default)]
pub struct History {
    back: Vec<Place>,
    forward: Vec<Place>,
    /// Files opened, the most recent last.
    recent: Vec<PathBuf>,
}

impl History {
    /// Remembers where the cursor was before a navigation. A new navigation forgets the places
    /// ahead, and places in a row on the same line become one.
    pub fn record(&mut self, from: Place) {
        self.forward.clear();
        push(&mut self.back, from);
    }

    /// Whether moving the cursor from `from` to `to` is a navigation, not ordinary editing.
    pub fn is_navigation(from: &Place, to: &Place) -> bool {
        from.path != to.path || from.line.abs_diff(to.line) >= LONG_JUMP
    }

    /// The place to go back to, from `current`, which becomes the first place ahead.
    pub fn back(&mut self, current: Place) -> Option<Place> {
        let place = pop_different(&mut self.back, &current)?;
        push(&mut self.forward, current);
        Some(place)
    }

    pub fn forward(&mut self, current: Place) -> Option<Place> {
        let place = pop_different(&mut self.forward, &current)?;
        push(&mut self.back, current);
        Some(place)
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// The places behind, the most recent first, for the list of the "Navegar para trás" button.
    pub fn back_places(&self, limit: usize) -> impl Iterator<Item = &Place> {
        self.back.iter().rev().take(limit)
    }

    pub fn forward_places(&self, limit: usize) -> impl Iterator<Item = &Place> {
        self.forward.iter().rev().take(limit)
    }

    /// Goes back `steps` places at once, as when choosing one in the list. `steps` starts at 1.
    pub fn back_by(&mut self, steps: usize, mut current: Place) -> Option<Place> {
        let mut reached = None;
        for _ in 0..steps {
            let place = self.back(current)?;
            current = place.clone();
            reached = Some(place);
        }
        reached
    }

    pub fn forward_by(&mut self, steps: usize, mut current: Place) -> Option<Place> {
        let mut reached = None;
        for _ in 0..steps {
            let place = self.forward(current)?;
            current = place.clone();
            reached = Some(place);
        }
        reached
    }

    /// Remembers a file that was opened or brought to the front.
    pub fn visit(&mut self, path: &Path) {
        // Written by the C# server; it may not be there next time.
        if crate::language::metadata_source::is_generated(path) {
            return;
        }
        self.recent.retain(|recent| recent != path);
        self.recent.push(path.to_path_buf());
        if self.recent.len() > RECENT_LIMIT {
            self.recent.remove(0);
        }
    }

    /// Files opened, the most recent first.
    pub fn recent_files(&self) -> impl Iterator<Item = &PathBuf> {
        self.recent.iter().rev()
    }

    pub fn set_recent_files(&mut self, files: Vec<PathBuf>) {
        self.recent = files.into_iter().rev().take(RECENT_LIMIT).collect();
        self.recent.reverse();
    }

    /// Follows a renamed or moved file or folder.
    pub fn remap(&mut self, from: &Path, to: &Path) {
        let places = self.back.iter_mut().chain(&mut self.forward);
        for place in places {
            if let Some(path) = crate::files::remap(&place.path, from, to) {
                place.path = path;
            }
        }
        for path in &mut self.recent {
            if let Some(remapped) = crate::files::remap(path, from, to) {
                *path = remapped;
            }
        }
    }

    /// Keeps the places on their lines after an edit replaced `removed` lines at `line` with
    /// `added` lines. Places inside removed lines move to where the edit starts.
    pub fn adjust(&mut self, path: &Path, line: u32, removed: u32, added: u32) {
        let places = self.back.iter_mut().chain(&mut self.forward);
        for place in places.filter(|place| place.path == path && place.line > line) {
            place.line = match place.line < line + removed {
                true => line,
                false => place.line - removed + added,
            };
        }
    }

    /// Forgets places in a file that no longer exists.
    pub fn forget(&mut self, path: &Path) {
        self.back.retain(|place| !place.path.starts_with(path));
        self.forward.retain(|place| !place.path.starts_with(path));
        self.recent.retain(|recent| !recent.starts_with(path));
    }
}

fn push(places: &mut Vec<Place>, place: Place) {
    if places.last().is_some_and(|last| last.same_line(&place)) {
        places.pop();
    }
    places.push(place);
    if places.len() > LIMIT {
        places.remove(0);
    }
}

/// The last place that is not where the cursor already is.
fn pop_different(places: &mut Vec<Place>, current: &Place) -> Option<Place> {
    while let Some(place) = places.pop() {
        if !place.same_line(current) {
            return Some(place);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str, line: u32) -> Place {
        Place::new(path, line, 0)
    }

    #[test]
    fn back_and_forward_walk_the_places() {
        let mut history = History::default();
        history.record(at("/a.cs", 1));
        history.record(at("/b.cs", 5));
        assert_eq!(history.back(at("/c.cs", 9)), Some(at("/b.cs", 5)));
        assert_eq!(history.back(at("/b.cs", 5)), Some(at("/a.cs", 1)));
        assert_eq!(history.back(at("/a.cs", 1)), None);
        assert_eq!(history.forward(at("/a.cs", 1)), Some(at("/b.cs", 5)));
        assert_eq!(history.forward(at("/b.cs", 5)), Some(at("/c.cs", 9)));
        assert!(!history.can_go_forward());
    }

    #[test]
    fn a_new_navigation_forgets_the_places_ahead() {
        let mut history = History::default();
        history.record(at("/a.cs", 1));
        history.back(at("/b.cs", 2));
        assert!(history.can_go_forward());
        history.record(at("/a.cs", 30));
        assert!(!history.can_go_forward());
    }

    #[test]
    fn places_on_the_same_line_merge() {
        let mut history = History::default();
        history.record(at("/a.cs", 3));
        history.record(Place::new("/a.cs", 3, 8));
        assert_eq!(history.back_places(10).count(), 1);
    }

    #[test]
    fn only_long_jumps_and_other_files_count() {
        assert!(History::is_navigation(&at("/a.cs", 1), &at("/b.cs", 1)));
        assert!(History::is_navigation(&at("/a.cs", 1), &at("/a.cs", 11)));
        assert!(!History::is_navigation(&at("/a.cs", 1), &at("/a.cs", 10)));
    }

    #[test]
    fn keeps_at_most_a_hundred_places() {
        let mut history = History::default();
        (0..150).for_each(|line| history.record(at("/a.cs", line)));
        assert_eq!(history.back_places(usize::MAX).count(), 100);
        assert_eq!(history.back_places(1).next(), Some(&at("/a.cs", 149)));
    }

    #[test]
    fn follows_renames_and_edits() {
        let mut history = History::default();
        history.record(at("/src/a.cs", 20));
        history.record(at("/src/a.cs", 2));
        history.record(at("/b.cs", 0));
        history.remap(Path::new("/src"), Path::new("/lib"));
        history.adjust(Path::new("/lib/a.cs"), 5, 1, 4);
        let places: Vec<_> = history.back_places(10).cloned().collect();
        assert_eq!(places, [at("/b.cs", 0), at("/lib/a.cs", 2), at("/lib/a.cs", 23)]);
        history.adjust(Path::new("/lib/a.cs"), 10, 20, 0);
        assert_eq!(history.back_places(10).nth(2), Some(&at("/lib/a.cs", 10)));
    }

    #[test]
    fn going_back_several_steps_at_once() {
        let mut history = History::default();
        history.record(at("/a.cs", 0));
        history.record(at("/b.cs", 0));
        history.record(at("/c.cs", 0));
        assert_eq!(history.back_by(3, at("/d.cs", 0)), Some(at("/a.cs", 0)));
        assert_eq!(history.forward_places(10).count(), 3);
    }

    #[test]
    fn recent_files_most_recent_first() {
        let mut history = History::default();
        history.visit(Path::new("/a.cs"));
        history.visit(Path::new("/b.cs"));
        history.visit(Path::new("/a.cs"));
        let recent: Vec<_> = history.recent_files().collect();
        assert_eq!(recent, [Path::new("/a.cs"), Path::new("/b.cs")]);
        history.forget(Path::new("/a.cs"));
        assert_eq!(history.recent_files().count(), 1);
        assert_eq!(at("/x/Pedido.cs", 41).label(), "Pedido.cs: 42");
    }
}
