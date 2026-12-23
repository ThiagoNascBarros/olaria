//! The fields of a snippet while it is being filled: `Tab` and `Shift+Tab` go through them,
//! typing in one changes its copies, and the cursor ends at `$end$` (OLARIA-036).

use std::ops::Range;

use super::Expansion;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// Every copy of each field, in byte offsets of the document.
    fields: Vec<Vec<Range<usize>>>,
    current: usize,
    end: usize,
}

impl Session {
    /// The fields of an expansion inserted at `at`. `None` when it has no field to fill.
    pub fn start(expansion: &Expansion, at: usize) -> Option<Self> {
        let fields: Vec<Vec<Range<usize>>> = expansion
            .fields
            .iter()
            .map(|field| {
                field.ranges.iter().map(|range| range.start + at..range.end + at).collect()
            })
            .collect();
        (!fields.is_empty()).then_some(Self { fields, current: 0, end: expansion.end + at })
    }

    /// The copies of the field being filled, to select them all.
    pub fn current(&self) -> &[Range<usize>] {
        &self.fields[self.current]
    }

    pub fn current_index(&self) -> usize {
        self.current
    }

    /// Every field, to show them with a border.
    pub fn all(&self) -> impl Iterator<Item = &Range<usize>> {
        self.fields.iter().flatten()
    }

    /// `Tab`: the next field, back to the first after the last, as in Visual Studio.
    pub fn next(&mut self) {
        self.current = (self.current + 1) % self.fields.len();
    }

    /// `Shift+Tab`.
    pub fn previous(&mut self) {
        self.current = (self.current + self.fields.len() - 1) % self.fields.len();
    }

    /// Where `Enter` or `Esc` leave the cursor.
    pub fn end(&self) -> usize {
        self.end
    }

    /// Follows an edit that replaced `start..old_end` with text ending at `new_end`. An edit
    /// inside a field grows or shrinks it; one elsewhere ends the session (`false`).
    pub fn follow_edit(&mut self, start: usize, old_end: usize, new_end: usize) -> bool {
        let inside =
            self.fields.iter().flatten().any(|range| range.start <= start && old_end <= range.end);
        if !inside {
            return false;
        }
        let moved =
            |at: usize| if at >= old_end { (at + new_end).saturating_sub(old_end) } else { at };
        for range in self.fields.iter_mut().flatten() {
            if range.start <= start && old_end <= range.end {
                range.end = (range.end + new_end).saturating_sub(old_end);
            } else if range.start >= old_end {
                *range = moved(range.start)..moved(range.end);
            }
        }
        if self.end >= old_end {
            self.end = moved(self.end);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editing::snippets::{Context, builtin, expand};

    fn for_loop(at: usize) -> Session {
        let catalog = builtin();
        let expansion = expand(catalog.by_shortcut("csharp", "for").unwrap(), &Context::default());
        Session::start(&expansion, at).unwrap()
    }

    #[test]
    fn tab_goes_around_the_fields() {
        let mut session = for_loop(10);
        assert_eq!(session.current(), [19..20, 26..27, 38..39]);
        session.next();
        assert_eq!(session.current(), std::slice::from_ref(&(30..36)));
        session.next();
        assert_eq!(session.current_index(), 0);
        session.previous();
        assert_eq!(session.current_index(), 1);
    }

    #[test]
    fn typing_in_the_linked_copies_moves_what_follows() {
        let mut session = for_loop(0);
        // The editor types "dx" over each "i", from the last copy to the first.
        for range in [28..29, 16..17, 9..10] {
            assert!(session.follow_edit(range.start, range.end, range.start + 2));
        }
        assert_eq!(session.current(), [9..11, 17..19, 30..32]);
        session.next();
        assert_eq!(session.current(), std::slice::from_ref(&(22..28)));
        // A field emptied with Backspace keeps its place.
        assert!(session.follow_edit(22, 28, 22));
        assert_eq!(session.current(), std::slice::from_ref(&(22..22)));
    }

    #[test]
    fn an_edit_outside_the_fields_ends_it() {
        let mut session = for_loop(10);
        assert!(!session.follow_edit(0, 0, 1));
    }
}
