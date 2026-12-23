//! Lines that differ between two versions of a text: the unsaved edits and the ones Git sees,
//! for the marks on the scrollbar (OLARIA-035).

use similar::{DiffOp, TextDiff};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    /// Lines were removed just before `start`; the range is empty.
    Deleted,
}

/// Lines of the newer text, starting at 0, end exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineChange {
    pub start: usize,
    pub end: usize,
    /// The lines of the older text it takes the place of; empty for new lines.
    pub old: (usize, usize),
    pub kind: ChangeKind,
}

/// What changed from `old` to `new`, by lines of `new`.
pub fn changed_lines(old: &str, new: &str) -> Vec<LineChange> {
    if old == new {
        return Vec::new();
    }
    let diff = TextDiff::from_lines(old, new);
    diff.ops()
        .iter()
        .filter_map(|op| {
            let (kind, (old_index, old_len), (start, len)) = match *op {
                DiffOp::Equal { .. } => return None,
                DiffOp::Insert { old_index, new_index, new_len } => {
                    (ChangeKind::Added, (old_index, 0), (new_index, new_len))
                }
                DiffOp::Delete { old_index, old_len, new_index } => {
                    (ChangeKind::Deleted, (old_index, old_len), (new_index, 0))
                }
                DiffOp::Replace { old_index, old_len, new_index, new_len } => {
                    (ChangeKind::Modified, (old_index, old_len), (new_index, new_len))
                }
            };
            Some(LineChange {
                start,
                end: start + len,
                old: (old_index, old_index + old_len),
                kind,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(start: usize, end: usize, old: (usize, usize), kind: ChangeKind) -> LineChange {
        LineChange { start, end, old, kind }
    }

    #[test]
    fn same_text_has_no_changes() {
        assert!(changed_lines("a\nb\n", "a\nb\n").is_empty());
    }

    #[test]
    fn added_modified_and_deleted_lines() {
        let old = "um\ndois\ntrês\nquatro\ncinco\n";
        let new = "zero\num\nDOIS\ntrês\ncinco\n";
        assert_eq!(
            changed_lines(old, new),
            [
                change(0, 1, (0, 0), ChangeKind::Added),
                change(2, 3, (1, 2), ChangeKind::Modified),
                change(4, 4, (3, 4), ChangeKind::Deleted),
            ]
        );
    }

    #[test]
    fn a_new_file_is_all_added() {
        assert_eq!(changed_lines("", "a\nb\n"), [change(0, 2, (0, 0), ChangeKind::Added)]);
    }
}
