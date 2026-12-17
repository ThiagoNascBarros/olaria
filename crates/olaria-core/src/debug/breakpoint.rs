//! Breakpoints, which keep existing while the program is stopped and the file is closed.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakpoint {
    pub path: PathBuf,
    /// 0-based.
    pub line: usize,
    /// Only stops when this expression is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

/// Where the code that was at `line` is after an edit.
pub fn line_after_edit(old: &str, new: &str, line: usize) -> usize {
    let (before, after) = (old.split('\n').count(), new.split('\n').count());
    let mut pairs = old.split('\n').zip(new.split('\n'));
    let mut changed = pairs.by_ref().take_while(|(old, new)| old == new).count();
    let (old_line, new_line) =
        (old.split('\n').nth(changed), new.split('\n').nth(changed).unwrap_or_default());
    // Enter in the middle or at the end of a line leaves its start where it was.
    if !new_line.trim().is_empty() && old_line.is_some_and(|old| old.starts_with(new_line)) {
        changed += 1;
    }
    if line < changed {
        return line;
    }
    let moved = (line + after).saturating_sub(before);
    moved.max(changed).min(after - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breakpoints_follow_their_line() {
        let text = "a\nbb\nc\nd";
        // New line before, at the start of the line itself, in its middle and after.
        assert_eq!(line_after_edit(text, "a\n\nbb\nc\nd", 1), 2);
        assert_eq!(line_after_edit(text, "a\nb\nb\nc\nd", 1), 1);
        assert_eq!(line_after_edit(text, "a\nb\nb\nc\nd", 2), 3);
        assert_eq!(line_after_edit(text, "a\nbb\nc\n\nd", 1), 1);
        // Lines deleted before and on top of the breakpoint.
        assert_eq!(line_after_edit(text, "bb\nc\nd", 2), 1);
        assert_eq!(line_after_edit(text, "a\nc\nd", 1), 1);
        assert_eq!(line_after_edit(text, "a", 3), 0);
    }
}
