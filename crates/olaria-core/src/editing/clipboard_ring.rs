//! The last texts copied or cut in Olaria, for `Ctrl+Shift+V` (OLARIA-036). Kept only in memory:
//! a copy can hold a password.

use std::collections::VecDeque;

/// How many copies are kept, as in Visual Studio.
pub const CAPACITY: usize = 20;
/// Larger copies are left out.
pub const MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClipboardRing {
    items: VecDeque<String>,
}

impl ClipboardRing {
    /// Remembers a copy. Empty or huge texts are left out; a text already in the ring moves to the
    /// top, as when Visual Studio pastes an older copy.
    pub fn push(&mut self, text: &str) {
        if text.is_empty() || text.len() > MAX_BYTES {
            return;
        }
        self.items.retain(|item| item != text);
        self.items.push_front(text.to_owned());
        self.items.truncate(CAPACITY);
    }

    /// The copies, newest first.
    pub fn items(&self) -> impl ExactSizeIterator<Item = &str> {
        self.items.iter().map(String::as_str)
    }

    pub fn get(&self, index: usize) -> Option<&str> {
        self.items.get(index).map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// The first lines of a copy, for the list, with `…` when there is more.
pub fn preview(text: &str, lines: usize) -> String {
    let shown: Vec<&str> = text.lines().take(lines).map(str::trim_end).collect();
    let mut joined = shown.join("\n");
    if text.lines().count() > lines {
        joined.push_str(" …");
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_twenty_newest_first() {
        let mut ring = ClipboardRing::default();
        for number in 0..25 {
            ring.push(&format!("cópia {number}"));
        }
        assert_eq!(ring.items().len(), CAPACITY);
        assert_eq!(ring.get(0), Some("cópia 24"));
        assert_eq!(ring.get(19), Some("cópia 5"));
    }

    #[test]
    fn moves_repeats_to_the_top_and_skips_empty_and_huge_copies() {
        let mut ring = ClipboardRing::default();
        ring.push("a");
        ring.push("a");
        ring.push("");
        ring.push(&"x".repeat(MAX_BYTES + 1));
        ring.push("b");
        ring.push("a");
        assert_eq!(ring.items().collect::<Vec<_>>(), ["a", "b"]);
        ring.clear();
        assert!(ring.is_empty());
    }

    #[test]
    fn preview_shows_three_lines() {
        assert_eq!(preview("um\ndois", 3), "um\ndois");
        assert_eq!(preview("um\ndois\ntrês\nquatro", 3), "um\ndois\ntrês …");
    }
}
