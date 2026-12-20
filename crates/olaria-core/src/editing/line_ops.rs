//! Line commands that act on every cursor at once, like the Visual Studio editor's Edit › Advanced.
//!
//! Each command is a pure function: it takes the text and the selections and returns the edits and
//! the selections that follow them. The editor applies the edits as one undo step.

use std::ops::Range;

/// A selection in bytes. `head` is where the cursor is; an empty selection is just a cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sel {
    pub anchor: usize,
    pub head: usize,
}

impl Sel {
    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head }
    }

    pub fn cursor(at: usize) -> Self {
        Self { anchor: at, head: at }
    }

    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    fn reversed(&self) -> bool {
        self.head < self.anchor
    }

    /// The same direction over another range.
    fn with_range(&self, range: Range<usize>) -> Self {
        match self.reversed() {
            true => Self::new(range.end, range.start),
            false => Self::new(range.start, range.end),
        }
    }

    fn shifted(&self, delta: isize) -> Self {
        let shift = |at: usize| at.saturating_add_signed(delta);
        Self::new(shift(self.anchor), shift(self.head))
    }
}

/// What a command does: edits in the current text and the selections after them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditPlan {
    /// Byte ranges of the text before the edits; they do not overlap and are in order.
    pub edits: Vec<(Range<usize>, String)>,
    pub selections: Vec<Sel>,
}

impl EditPlan {
    /// Applies the edits to `text`. Used by tests and by the editor to check a plan.
    pub fn apply(&self, text: &str) -> String {
        let mut result = String::with_capacity(text.len());
        let mut at = 0;
        for (range, new_text) in &self.edits {
            result.push_str(&text[at..range.start]);
            result.push_str(new_text);
            at = range.end;
        }
        result.push_str(&text[at..]);
        result
    }

    /// One edit that covers all others, never empty. A single replacement is one undo step in the
    /// editor, and a non-empty one never joins the typing before it.
    pub fn as_single_edit(&self, text: &str) -> Option<(Range<usize>, String)> {
        let start = self.edits.first()?.0.start;
        let end = self.edits.last()?.0.end;
        let mut range = start..end;
        if range.is_empty() {
            match text[end..].chars().next() {
                Some(next) => range.end += next.len_utf8(),
                None => range.start -= text[..start].chars().next_back()?.len_utf8(),
            }
        }
        let inner = EditPlan {
            edits: self
                .edits
                .iter()
                .map(|(edit, new_text)| {
                    (edit.start - range.start..edit.end - range.start, new_text.clone())
                })
                .collect(),
            selections: Vec::new(),
        };
        Some((range.clone(), inner.apply(&text[range])))
    }
}

/// How to indent a new line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indent {
    pub use_tabs: bool,
    pub width: usize,
}

impl Indent {
    fn unit(&self) -> String {
        match self.use_tabs {
            true => "\t".into(),
            false => " ".repeat(self.width),
        }
    }
}

/// Line positions of a text.
pub(crate) struct Lines<'a> {
    text: &'a str,
    starts: Vec<usize>,
    pub(crate) newline: &'static str,
}

impl<'a> Lines<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1));
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        Self { text, starts: starts.collect(), newline }
    }

    pub(crate) fn text(&self) -> &'a str {
        self.text
    }

    pub(crate) fn count(&self) -> usize {
        self.starts.len()
    }

    pub(crate) fn line_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|&start| start <= offset) - 1
    }

    pub(crate) fn start(&self, line: usize) -> usize {
        self.starts[line]
    }

    /// End of the line's content, before `\r\n` or `\n`.
    pub(crate) fn end(&self, line: usize) -> usize {
        let full = self.full_end(line);
        let content = &self.text[self.start(line)..full];
        let content = content.strip_suffix('\n').unwrap_or(content);
        let content = content.strip_suffix('\r').unwrap_or(content);
        self.start(line) + content.len()
    }

    /// Start of the next line, or the end of the text.
    pub(crate) fn full_end(&self, line: usize) -> usize {
        self.starts.get(line + 1).copied().unwrap_or(self.text.len())
    }

    pub(crate) fn content(&self, line: usize) -> &'a str {
        &self.text[self.start(line)..self.end(line)]
    }

    pub(crate) fn has_newline(&self, line: usize) -> bool {
        self.full_end(line) > self.end(line)
    }

    /// Leading spaces and tabs.
    pub(crate) fn indent(&self, line: usize) -> &'a str {
        let content = self.content(line);
        &content[..content.len() - content.trim_start_matches([' ', '\t']).len()]
    }

    /// Lines a selection touches. A selection that ends at the start of a line does not touch it.
    pub(crate) fn touched(&self, sel: &Sel) -> Range<usize> {
        let first = self.line_of(sel.start());
        let mut last = self.line_of(sel.end());
        if !sel.is_empty() && last > first && self.start(last) == sel.end() {
            last -= 1;
        }
        first..last + 1
    }

    /// Groups of lines touched by the selections, merged when they overlap or meet, with the
    /// selections of each group.
    pub(crate) fn blocks(&self, sels: &[Sel]) -> Vec<(Range<usize>, Vec<Sel>)> {
        self.groups(sels, true)
    }

    /// Like [`Self::blocks`], but neighboring lines stay apart: for commands that act on each line.
    pub(crate) fn each_line(&self, sels: &[Sel]) -> Vec<(Range<usize>, Vec<Sel>)> {
        self.groups(sels, false)
    }

    fn groups(&self, sels: &[Sel], merge_neighbors: bool) -> Vec<(Range<usize>, Vec<Sel>)> {
        let mut sorted = sels.to_vec();
        sorted.sort_by_key(Sel::start);
        let mut blocks: Vec<(Range<usize>, Vec<Sel>)> = Vec::new();
        for sel in sorted {
            let lines = self.touched(&sel);
            match blocks.last_mut() {
                Some((block, members))
                    if lines.start < block.end || (merge_neighbors && lines.start == block.end) =>
                {
                    block.end = block.end.max(lines.end);
                    members.push(sel);
                }
                _ => blocks.push((lines, vec![sel])),
            }
        }
        blocks
    }
}

/// Edits in the text and the selections that go with them.
type Group = (Vec<(Range<usize>, String)>, Vec<Sel>);

/// Puts together groups in text order: each group's selections are in the text before the edits,
/// moved only by the group's own edits; the edits of earlier groups shift them here.
fn assemble(groups: Vec<Group>) -> EditPlan {
    let mut plan = EditPlan::default();
    let mut delta = 0isize;
    for (edits, sels) in groups {
        plan.selections.extend(sels.iter().map(|sel| sel.shifted(delta)));
        for (range, new_text) in edits {
            delta += new_text.len() as isize - range.len() as isize;
            plan.edits.push((range, new_text));
        }
    }
    plan
}

/// Where a position ends up after the edits. `right` keeps it after text inserted exactly there.
pub(crate) fn map_offset(edits: &[(Range<usize>, String)], offset: usize, right: bool) -> usize {
    let mut delta = 0isize;
    for (range, new_text) in edits {
        let inserted = new_text.len() as isize;
        if range.end < offset || (range.end == offset && (right || !range.is_empty())) {
            delta += inserted - range.len() as isize;
        } else if range.start < offset {
            // Inside a replaced range: goes to its start (or its end, for text that moves right).
            let to = range.start as isize + if right { inserted } else { 0 };
            return (to + delta) as usize;
        } else {
            break;
        }
    }
    (offset as isize + delta) as usize
}

/// Maps every selection through the edits, keeping inserted text inside a selection that starts
/// at the insertion point.
pub(crate) fn plan_with_mapped(sels: &[Sel], edits: Vec<(Range<usize>, String)>) -> EditPlan {
    let selections = sels
        .iter()
        .map(|sel| match sel.is_empty() {
            true => Sel::cursor(map_offset(&edits, sel.head, true)),
            false => sel.with_range(
                map_offset(&edits, sel.start(), false)..map_offset(&edits, sel.end(), true),
            ),
        })
        .collect();
    EditPlan { edits, selections }
}

/// `Ctrl+D`: a cursor duplicates its line below and goes to the copy; a selection is copied right
/// after itself and the copy is selected.
pub fn duplicate(text: &str, sels: &[Sel]) -> EditPlan {
    let lines = Lines::new(text);
    let (cursors, ranges): (Vec<Sel>, Vec<Sel>) = sels.iter().partition(|sel| sel.is_empty());
    let mut groups = Vec::new();
    for (block, members) in lines.each_line(&cursors) {
        let last = block.end - 1;
        let content = &text[lines.start(block.start)..lines.end(last)];
        let (at, copy, shift) = match lines.has_newline(last) {
            true => (lines.full_end(last), format!("{content}{}", lines.newline), None),
            false => (text.len(), format!("{}{content}", lines.newline), Some(lines.newline.len())),
        };
        let shift = (at - lines.start(block.start) + shift.unwrap_or(0)) as isize;
        let moved = members.iter().map(|sel| sel.shifted(shift)).collect();
        groups.push((at, vec![(at..at, copy)], moved));
    }
    for sel in ranges {
        let copy = text[sel.range()].to_owned();
        let len = copy.len();
        let moved = sel.with_range(sel.end()..sel.end() + len);
        groups.push((sel.end(), vec![(sel.end()..sel.end(), copy)], vec![moved]));
    }
    groups.sort_by_key(|(at, ..)| *at);
    assemble(groups.into_iter().map(|(_, edits, sels)| (edits, sels)).collect())
}

/// `Alt+↑` / `Alt+↓`: moves the touched lines past the line above or below. Nothing moves when
/// a block is already at the first or last line.
pub fn move_lines(text: &str, sels: &[Sel], up: bool) -> EditPlan {
    let lines = Lines::new(text);
    let blocks = lines.blocks(sels);
    let at_edge = blocks.iter().any(|(block, _)| match up {
        true => block.start == 0,
        false => block.end == lines.count(),
    });
    if at_edge || blocks.is_empty() {
        return EditPlan { edits: Vec::new(), selections: sels.to_vec() };
    }
    let nl = lines.newline;
    let mut groups = Vec::new();
    for (block, members) in blocks {
        let (first, last) = (block.start, block.end - 1);
        let body = &text[lines.start(first)..lines.end(last)];
        let (range, new_text, shift) = match up {
            true => {
                let other = lines.content(first - 1);
                let tail = if lines.has_newline(last) { nl } else { "" };
                let range = lines.start(first - 1)..lines.full_end(last);
                (range, format!("{body}{nl}{other}{tail}"), -((other.len() + nl.len()) as isize))
            }
            false => {
                let other = lines.content(last + 1);
                let tail = if lines.has_newline(last + 1) { nl } else { "" };
                let range = lines.start(first)..lines.full_end(last + 1);
                (range, format!("{other}{nl}{body}{tail}"), (other.len() + nl.len()) as isize)
            }
        };
        let moved = members.iter().map(|sel| sel.shifted(shift)).collect();
        groups.push((vec![(range, new_text)], moved));
    }
    assemble(groups)
}

/// `Ctrl+Shift+L`: removes the touched lines. The cursor goes to the start of the line that takes
/// their place.
pub fn delete_lines(text: &str, sels: &[Sel]) -> EditPlan {
    let (plan, _) = remove_lines(text, sels);
    plan
}

/// `Ctrl+L`, and `Ctrl+X` with no selection: removes the touched lines and returns them for the
/// clipboard, each ending with a line break.
pub fn cut_lines(text: &str, sels: &[Sel]) -> (EditPlan, String) {
    remove_lines(text, sels)
}

fn remove_lines(text: &str, sels: &[Sel]) -> (EditPlan, String) {
    let lines = Lines::new(text);
    let mut clipboard = String::new();
    let mut groups = Vec::new();
    for (block, _) in lines.blocks(sels) {
        let (first, last) = (block.start, block.end - 1);
        clipboard.push_str(&text[lines.start(first)..lines.end(last)]);
        clipboard.push_str(lines.newline);
        let mut range = lines.start(first)..lines.full_end(last);
        if !lines.has_newline(last) && first > 0 {
            // The last line has no line break: take the one before it instead.
            range.start = lines.end(first - 1);
        }
        let cursor = match range.start < lines.start(first) {
            true => Sel::cursor(lines.start(first - 1)),
            false => Sel::cursor(lines.start(first)),
        };
        groups.push((vec![(range, String::new())], vec![cursor]));
    }
    let mut plan = assemble(groups);
    plan.selections.dedup();
    (plan, clipboard)
}

/// Pastes whole lines cut by [`cut_lines`]: they go above each cursor's line, as in Visual Studio.
pub fn paste_lines(text: &str, sels: &[Sel], clipboard: &str) -> EditPlan {
    let lines = Lines::new(text);
    let mut clip = clipboard.replace("\r\n", "\n");
    if !clip.ends_with('\n') {
        clip.push('\n');
    }
    let clip = clip.replace('\n', lines.newline);
    let mut groups = Vec::new();
    for (block, members) in lines.blocks(sels) {
        let at = lines.start(block.start);
        let moved = members.iter().map(|sel| sel.shifted(clip.len() as isize)).collect();
        groups.push((vec![(at..at, clip.clone())], moved));
    }
    assemble(groups)
}

/// `Ctrl+Enter` / `Ctrl+Shift+Enter`: a new line above or below with the current line's indent,
/// one level more below a line that ends with `{`.
pub fn open_line(text: &str, sels: &[Sel], above: bool, indent: &Indent) -> EditPlan {
    let lines = Lines::new(text);
    let mut groups = Vec::new();
    for (block, _) in lines.each_line(sels) {
        let line = if above { block.start } else { block.end - 1 };
        let mut prefix = lines.indent(line).to_owned();
        if !above && lines.content(line).trim_end().ends_with('{') {
            prefix.push_str(&indent.unit());
        }
        let nl = lines.newline;
        let (at, new_text, cursor) = match above {
            true => {
                let at = lines.start(line);
                (at, format!("{prefix}{nl}"), at + prefix.len())
            }
            false => {
                let at = lines.end(line);
                (at, format!("{nl}{prefix}"), at + nl.len() + prefix.len())
            }
        };
        groups.push((vec![(at..at, new_text)], vec![Sel::cursor(cursor)]));
    }
    assemble(groups)
}

/// `Ctrl+Shift+U` / `Ctrl+U`: changes the case of the selection, or of the character at a cursor.
pub fn change_case(text: &str, sels: &[Sel], upper: bool) -> EditPlan {
    let convert = |part: &str| match upper {
        true => part.to_uppercase(),
        false => part.to_lowercase(),
    };
    let mut sorted = sels.to_vec();
    sorted.sort_by_key(Sel::start);
    let mut groups = Vec::new();
    for sel in sorted {
        let range = match sel.is_empty() {
            true => match text[sel.head..].chars().next() {
                Some(char) if char != '\n' && char != '\r' => sel.head..sel.head + char.len_utf8(),
                _ => {
                    groups.push((Vec::new(), vec![sel]));
                    continue;
                }
            },
            false => sel.range(),
        };
        let new_text = convert(&text[range.clone()]);
        let after = match sel.is_empty() {
            true => sel,
            false => sel.with_range(range.start..range.start + new_text.len()),
        };
        groups.push((vec![(range, new_text)], vec![after]));
    }
    assemble(groups)
}

/// `Shift+Alt+L, Shift+Alt+J`: joins a line with the next one, or the touched lines, with one
/// space and without the indentation of the joined lines.
pub fn join_lines(text: &str, sels: &[Sel]) -> EditPlan {
    let lines = Lines::new(text);
    let mut groups = Vec::new();
    for (block, members) in lines.each_line(sels) {
        let last = match block.len() {
            1 => block.start + 1,
            _ => block.end - 1,
        };
        if last >= lines.count() {
            groups.push((Vec::new(), members));
            continue;
        }
        let mut edits = Vec::new();
        let mut cursor = 0;
        for line in block.start..last {
            let content = lines.content(line);
            let start = lines.start(line) + content.trim_end().len();
            let next = lines.content(line + 1).trim_start();
            let end = lines.end(line + 1) - next.len();
            let joiner = if content.trim().is_empty() || next.is_empty() { "" } else { " " };
            edits.push((start..end, joiner.to_owned()));
            cursor = start;
        }
        let selection = match members.as_slice() {
            [single] if single.is_empty() => vec![Sel::cursor(cursor)],
            _ => plan_with_mapped(&members, edits.clone()).selections,
        };
        groups.push((edits, selection));
    }
    assemble(groups)
}

#[cfg(test)]
pub(crate) mod tests;
