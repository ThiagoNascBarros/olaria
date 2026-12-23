//! Merging three versions of a file (OLARIA-060): the base, the one that is checked out and the
//! one that comes in. What only one side changed is taken; what both changed is a conflict, solved
//! by picking sides or by editing the result.

use std::{collections::VecDeque, ops::Range};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeSide {
    /// "Entrada": the version being brought in.
    Incoming,
    /// "Atual": the version that is checked out.
    Current,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionKind {
    Same,
    /// Only the current version changed it.
    Current,
    /// Only the incoming version changed it.
    Incoming,
    /// Both made the same change.
    Both,
    Conflict,
}

/// Lines of the versions that belong together, starting at 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    pub kind: RegionKind,
    pub base: Range<usize>,
    pub current: Range<usize>,
    pub incoming: Range<usize>,
    /// Where it is in the result.
    pub result: Range<usize>,
    /// The sides picked for a conflict, in the order they go to the result.
    pub picks: Vec<MergeSide>,
    /// A conflict whose lines in the result were written by hand, or accepted as they are.
    pub by_hand: bool,
}

impl Region {
    pub fn is_pending(&self) -> bool {
        self.kind == RegionKind::Conflict && self.picks.is_empty() && !self.by_hand
    }

    pub fn side(&self, side: MergeSide) -> Range<usize> {
        match side {
            MergeSide::Incoming => self.incoming.clone(),
            MergeSide::Current => self.current.clone(),
        }
    }
}

/// The three versions and the result. A text is its lines without the endings, so one that ends
/// with a line break has an empty last line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    base: Vec<String>,
    current: Vec<String>,
    incoming: Vec<String>,
    result: Vec<String>,
    regions: Vec<Region>,
}

/// Lines replaced by others.
#[derive(Debug, Clone)]
struct Hunk {
    old: Range<usize>,
    new: Range<usize>,
}

fn lines(text: &str) -> Vec<String> {
    text.split('\n').map(str::to_owned).collect()
}

fn hunks(old: &[String], new: &[String]) -> VecDeque<Hunk> {
    let mut hunks: VecDeque<Hunk> = VecDeque::new();
    for block in similar::capture_diff_slices(similar::Algorithm::Myers, old, new) {
        if block.tag() == similar::DiffTag::Equal {
            continue;
        }
        let (old, new) = (block.old_range(), block.new_range());
        match hunks.back_mut() {
            Some(last) if last.old.end == old.start && last.new.end == new.start => {
                last.old.end = old.end;
                last.new.end = new.end;
            }
            _ => hunks.push_back(Hunk { old, new }),
        }
    }
    hunks
}

/// What a side changed in some lines of the base.
struct Changes {
    hunks: VecDeque<Hunk>,
    /// The first line of the side that is not in a region yet, for the same line of the base.
    next: usize,
}

impl Changes {
    fn start(&self) -> Option<usize> {
        self.hunks.front().map(|hunk| hunk.old.start)
    }

    /// Takes the next hunk if it touches `base`, which grows to have it.
    fn take(&mut self, base: &mut Range<usize>) -> Option<Hunk> {
        self.start().filter(|start| *start <= base.end)?;
        let hunk = self.hunks.pop_front()?;
        base.end = base.end.max(hunk.old.end);
        Some(hunk)
    }

    /// The lines of the side for the next `count` lines of the base, changed by `taken`.
    fn advance(&mut self, count: usize, taken: &[Hunk]) -> Range<usize> {
        let removed: usize = taken.iter().map(|hunk| hunk.old.len()).sum();
        let added: usize = taken.iter().map(|hunk| hunk.new.len()).sum();
        let start = self.next;
        self.next += count + added - removed;
        start..self.next
    }
}

/// Without spaces, for comparing lines when they do not matter.
fn keys(lines: &[String], ignore_space: bool) -> Vec<String> {
    match ignore_space {
        true => lines.iter().map(|line| line.split_whitespace().collect()).collect(),
        false => lines.to_vec(),
    }
}

impl Merge {
    /// The same regions as `git merge-file --diff3`. With `ignore_space`, a change only in spaces
    /// is no change.
    pub fn new(base: &str, current: &str, incoming: &str, ignore_space: bool) -> Self {
        let [base, current, incoming] = [base, current, incoming].map(lines);
        let base_keys = keys(&base, ignore_space);
        let current_keys = keys(&current, ignore_space);
        let incoming_keys = keys(&incoming, ignore_space);
        let mut ours = Changes { hunks: hunks(&base_keys, &current_keys), next: 0 };
        let mut theirs = Changes { hunks: hunks(&base_keys, &incoming_keys), next: 0 };
        let mut merge = Self { base, current, incoming, result: Vec::new(), regions: Vec::new() };
        let mut done = 0;
        while let Some(start) = ours.start().into_iter().chain(theirs.start()).min() {
            merge.push(RegionKind::Same, done..start, &mut ours, &mut theirs, [&[], &[]]);
            let mut range = start..start;
            let (mut from_ours, mut from_theirs) = (Vec::new(), Vec::new());
            loop {
                let ours = ours.take(&mut range);
                let theirs = theirs.take(&mut range);
                if ours.is_none() && theirs.is_none() {
                    break;
                }
                from_ours.extend(ours);
                from_theirs.extend(theirs);
            }
            let kind = match (&from_ours[..], &from_theirs[..]) {
                (_, []) => RegionKind::Current,
                ([], _) => RegionKind::Incoming,
                ([ours], [theirs])
                    if ours.old == theirs.old
                        && current_keys[ours.new.clone()] == incoming_keys[theirs.new.clone()] =>
                {
                    RegionKind::Both
                }
                _ => RegionKind::Conflict,
            };
            done = range.end;
            merge.push(kind, range, &mut ours, &mut theirs, [&from_ours, &from_theirs]);
        }
        merge.push(RegionKind::Same, done..merge.base.len(), &mut ours, &mut theirs, [&[], &[]]);
        merge
    }

    fn push(
        &mut self,
        kind: RegionKind,
        base: Range<usize>,
        ours: &mut Changes,
        theirs: &mut Changes,
        taken: [&[Hunk]; 2],
    ) {
        let current = ours.advance(base.len(), taken[0]);
        let incoming = theirs.advance(base.len(), taken[1]);
        if base.is_empty() && current.is_empty() && incoming.is_empty() {
            return;
        }
        let text = match kind {
            RegionKind::Same | RegionKind::Current | RegionKind::Both => {
                &self.current[current.clone()]
            }
            RegionKind::Incoming => &self.incoming[incoming.clone()],
            // Until a side is picked, the result has what there was before.
            RegionKind::Conflict => &self.base[base.clone()],
        };
        let start = self.result.len();
        self.result.extend_from_slice(text);
        let result = start..self.result.len();
        let region =
            Region { kind, base, current, incoming, result, picks: Vec::new(), by_hand: false };
        self.regions.push(region);
    }

    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    /// The conflicts and their places in [`Self::regions`].
    pub fn conflicts(&self) -> impl Iterator<Item = (usize, &Region)> {
        let regions = self.regions.iter().enumerate();
        regions.filter(|(_, region)| region.kind == RegionKind::Conflict)
    }

    /// How many conflicts wait for a decision.
    pub fn pending(&self) -> usize {
        self.regions.iter().filter(|region| region.is_pending()).count()
    }

    pub fn text(&self) -> String {
        self.result.join("\n")
    }

    fn lines_of(&self, region: &Region, picks: &[MergeSide]) -> Vec<String> {
        if picks.is_empty() {
            return self.base[region.base.clone()].to_vec();
        }
        let lines = picks.iter().flat_map(|side| match side {
            MergeSide::Incoming => &self.incoming[region.incoming.clone()],
            MergeSide::Current => &self.current[region.current.clone()],
        });
        lines.cloned().collect()
    }

    /// Fills a conflict with these sides. Without any, it goes back to waiting.
    pub fn pick(&mut self, index: usize, picks: Vec<MergeSide>) {
        let Some(region) = self.regions.get(index) else { return };
        if region.kind != RegionKind::Conflict {
            return;
        }
        let lines = self.lines_of(region, &picks);
        let (range, count) = (region.result.clone(), lines.len());
        self.result.splice(range.clone(), lines);
        let region = &mut self.regions[index];
        region.picks = picks;
        region.by_hand = false;
        region.result.end = range.start + count;
        for region in &mut self.regions[index + 1..] {
            region.result.start = region.result.start - range.len() + count;
            region.result.end = region.result.end - range.len() + count;
        }
    }

    /// Adds or takes away a side. The order of the picks is the order of the lines.
    pub fn toggle(&mut self, index: usize, side: MergeSide) {
        let Some(region) = self.regions.get(index) else { return };
        let mut picks = region.picks.clone();
        match picks.iter().position(|picked| *picked == side) {
            Some(at) => drop(picks.remove(at)),
            None => picks.push(side),
        }
        self.pick(index, picks);
    }

    /// Fills every conflict with one side.
    pub fn pick_all(&mut self, side: MergeSide) {
        for index in 0..self.regions.len() {
            self.pick(index, vec![side]);
        }
    }

    /// Accepts what the result has for a waiting conflict, or puts it back to waiting.
    pub fn toggle_by_hand(&mut self, index: usize) {
        let Some(region) = self.regions.get_mut(index) else { return };
        if region.is_pending() {
            region.by_hand = true;
        } else if region.kind == RegionKind::Conflict {
            region.by_hand = false;
            region.picks.clear();
        }
    }

    /// The result was edited. A conflict whose lines changed becomes solved by hand, unless they
    /// are again what some picks give.
    pub fn set_text(&mut self, text: &str) {
        let new = lines(text);
        let mut touched = Vec::new();
        // From the end, so that the lines before keep their numbers.
        for hunk in hunks(&self.result, &new).iter().rev() {
            touched.extend(self.move_lines(&hunk.old, hunk.new.len()));
        }
        self.result = new;
        for index in touched {
            self.recognize(index);
        }
    }

    /// Lines were replaced: gives the new ones to a region. Returns the conflicts they were in.
    fn move_lines(&mut self, old: &Range<usize>, added: usize) -> Vec<usize> {
        let hit = |region: &Region| match old.is_empty() {
            true => region.result.start <= old.start && old.start <= region.result.end,
            false => region.result.start < old.end && old.start < region.result.end,
        };
        let mut hits: Vec<_> =
            (0..self.regions.len()).filter(|index| hit(&self.regions[*index])).collect();
        let is_conflict = |index: &usize| self.regions[*index].kind == RegionKind::Conflict;
        let Some(owner) = hits.iter().copied().find(is_conflict).or(hits.first().copied()) else {
            return Vec::new();
        };
        if old.is_empty() {
            // New lines between two regions belong to only one of them.
            hits = vec![owner];
        }
        let mut start = hits.first().map_or(0, |index| self.regions[*index].result.start);
        for (index, region) in self.regions.iter_mut().enumerate().skip(hits[0]) {
            let range = region.result.clone();
            let removed = range.end.min(old.end).saturating_sub(range.start.max(old.start));
            let count = range.len() - removed + if index == owner { added } else { 0 };
            region.result = start..start + count;
            start += count;
        }
        let is_conflict = |index: &usize| self.regions[*index].kind == RegionKind::Conflict;
        hits.retain(is_conflict);
        hits
    }

    fn recognize(&mut self, index: usize) {
        use MergeSide::{Current, Incoming};
        let region = &self.regions[index];
        let written = &self.result[region.result.clone()];
        let known = [
            region.picks.clone(),
            vec![],
            vec![Incoming],
            vec![Current],
            vec![Incoming, Current],
            vec![Current, Incoming],
        ];
        let picks = known.into_iter().find(|picks| self.lines_of(region, picks) == written);
        let region = &mut self.regions[index];
        region.by_hand = picks.is_none();
        region.picks = picks.unwrap_or_default();
    }

    /// The result with Git's markers around what still waits, as `git merge-file --diff3` writes.
    pub fn marked_text(&self, current: &str, base: &str, incoming: &str) -> String {
        let mut lines = Vec::new();
        for region in &self.regions {
            if !region.is_pending() {
                lines.extend_from_slice(&self.result[region.result.clone()]);
                continue;
            }
            lines.push(format!("<<<<<<< {current}"));
            lines.extend_from_slice(&self.current[region.current.clone()]);
            lines.push(format!("||||||| {base}"));
            lines.extend_from_slice(&self.base[region.base.clone()]);
            lines.push("=======".to_owned());
            lines.extend_from_slice(&self.incoming[region.incoming.clone()]);
            lines.push(format!(">>>>>>> {incoming}"));
        }
        lines.join("\n")
    }

    /// Goes on from a file that may be partly solved already. A file whose markers are not around
    /// these conflicts says nothing, and the merge starts over.
    pub fn resume(&mut self, text: &str) {
        if let Some(text) = self.without_markers(text) {
            self.set_text(&text);
        }
    }

    /// The text with each marked conflict as the result shows one that waits.
    fn without_markers(&self, text: &str) -> Option<String> {
        #[derive(PartialEq)]
        enum Part {
            Outside,
            Current,
            Base,
            Incoming,
        }
        let mut part = Part::Outside;
        let (mut ours, mut theirs, mut found) = (Vec::new(), Vec::new(), Vec::new());
        let mut conflicts = self.conflicts();
        for line in text.split('\n') {
            match part {
                Part::Outside if line.starts_with("<<<<<<< ") => part = Part::Current,
                Part::Outside => found.push(line),
                Part::Current if line.starts_with("|||||||") => part = Part::Base,
                Part::Current | Part::Base if line == "=======" => part = Part::Incoming,
                Part::Current => ours.push(line),
                Part::Base => {}
                Part::Incoming if line.starts_with(">>>>>>> ") => {
                    let (_, region) = conflicts.find(|(_, region)| {
                        self.current[region.current.clone()] == ours[..]
                            && self.incoming[region.incoming.clone()] == theirs[..]
                    })?;
                    found.extend(self.base[region.base.clone()].iter().map(String::as_str));
                    ours.clear();
                    theirs.clear();
                    part = Part::Outside;
                }
                Part::Incoming => theirs.push(line),
            }
        }
        (part == Part::Outside).then(|| found.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::{MergeSide::*, *};

    const BASE: &str = "a\nb\nc\nd\ne\nf\ng\nh\n";
    const CURRENT: &str = "a\nB1\nc\nd\nE1\ne2\nf\ng\nh\n";
    const INCOMING: &str = "a\nB2\nc\nd\nE3\nf\ng\nH\ni\n";

    fn merge() -> Merge {
        Merge::new(BASE, CURRENT, INCOMING, false)
    }

    fn conflicts(merge: &Merge) -> Vec<usize> {
        merge.conflicts().map(|(index, _)| index).collect()
    }

    fn git(base: &str, current: &str, incoming: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in [("base", base), ("current", current), ("incoming", incoming)] {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let output = Command::new("git")
            .current_dir(dir.path())
            .args(["merge-file", "-p", "--diff3", "current", "base", "incoming"])
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn gives_the_same_as_git() {
        let texts = [
            BASE,
            CURRENT,
            INCOMING,
            "a\nc\nd\ne\nf\ng\nh\n",
            "x\ny\na\nb\nc\nd\ne\nf\ng\nh\n",
            "a\nb\nc\nd\ne\nf\ng\nh\nz\n",
            "a\nb\nC\nd\ne\nf\ng\nh\n",
            "a\nb\nc\nD\ne\nf\ng\nh\n",
            "a\nh\n",
            "",
            "a\nb\nc\nnovo\nd\ne\nf\ng\nh\n",
            "a\nB1\nX\nd\nE1\ne2\nf\nh\n",
        ];
        for current in texts {
            for incoming in texts {
                for base in [BASE, ""] {
                    let merge = Merge::new(base, current, incoming, false);
                    let ours = merge.marked_text("current", "base", "incoming");
                    assert_eq!(
                        ours,
                        git(base, current, incoming),
                        "{base:?} {current:?} {incoming:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn takes_what_only_one_side_changed_and_waits_for_the_rest() {
        let mut merge = merge();
        assert_eq!(merge.pending(), 2);
        assert_eq!(merge.text(), "a\nb\nc\nd\ne\nf\ng\nH\ni\n");
        let [first, second] = conflicts(&merge)[..] else { panic!() };
        merge.toggle(second, Incoming);
        merge.toggle(second, Current);
        assert_eq!(merge.text(), "a\nb\nc\nd\nE3\nE1\ne2\nf\ng\nH\ni\n");
        merge.toggle(first, Current);
        assert_eq!(merge.pending(), 0);
        assert_eq!(merge.text(), "a\nB1\nc\nd\nE3\nE1\ne2\nf\ng\nH\ni\n");
        merge.toggle(second, Incoming);
        assert_eq!(merge.text(), "a\nB1\nc\nd\nE1\ne2\nf\ng\nH\ni\n");
        merge.pick_all(Incoming);
        assert_eq!(merge.text(), INCOMING);
        merge.toggle(first, Incoming);
        assert_eq!(merge.pending(), 1);
        merge.toggle_by_hand(first);
        assert_eq!((merge.pending(), merge.regions()[first].by_hand), (0, true));
    }

    #[test]
    fn editing_solves_the_conflict_of_those_lines() {
        let mut merge = merge();
        let [first, second] = conflicts(&merge)[..] else { panic!() };
        // Outside the conflicts, the lines only move.
        merge.set_text("novo\na\nb\nc\nd\ne\nf\ng\nH\ni\n");
        assert_eq!((merge.pending(), merge.regions()[first].result.clone()), (2, 2..3));
        merge.set_text("novo\na\nb\nc\nd\nE1 e E3\nmais\nf\ng\nH\ni\n");
        assert_eq!((merge.pending(), merge.regions()[second].by_hand), (1, true));
        assert_eq!(merge.regions()[second].result, 5..7);
        merge.toggle(first, Current);
        assert_eq!(merge.text(), "novo\na\nB1\nc\nd\nE1 e E3\nmais\nf\ng\nH\ni\n");
        // As when undoing: back to waiting, or to what a pick gives.
        merge.set_text("novo\na\nb\nc\nd\nE3\nf\ng\nH\ni\n");
        assert!(merge.regions()[first].is_pending());
        assert_eq!(merge.regions()[second].picks, [Incoming]);
    }

    #[test]
    fn lines_written_where_both_only_added_solve_it() {
        let mut merge = Merge::new("a\nb\n", "a\nx\nb\n", "a\ny\nb\n", false);
        assert_eq!((merge.pending(), merge.text().as_str()), (1, "a\nb\n"));
        merge.set_text("a\nxy\nb\n");
        assert_eq!(merge.pending(), 0);
        merge.set_text("a\nxy\nmais\nb\n");
        let index = conflicts(&merge)[0];
        assert_eq!(merge.regions()[index].result, 1..3);
        merge.set_text("");
        assert_eq!(merge.text(), "");
    }

    #[test]
    fn spaces_can_be_ignored() {
        let (base, current) = ("a\nb\nc\n", "a\n  b\nc\n");
        assert_eq!(Merge::new(base, current, "a\nB\nc\n", false).pending(), 1);
        let merge = Merge::new(base, current, "a\nB\nc\n", true);
        assert_eq!((merge.pending(), merge.text().as_str()), (0, "a\nB\nc\n"));
        assert_eq!(Merge::new(base, current, base, true).text(), current);
    }

    #[test]
    fn goes_on_from_a_file_solved_in_part() {
        let mut solved = merge();
        let [first, second] = conflicts(&solved)[..] else { panic!() };
        solved.toggle(first, Current);
        let text = solved.marked_text("main", "base", "outra");
        let mut resumed = merge();
        resumed.resume(&text);
        assert_eq!(resumed.regions()[first].picks, [Current]);
        assert!(resumed.regions()[second].is_pending());
        // Markers that are not of these conflicts, or without an end.
        for text in ["<<<<<<< x\nq\n=======\nw\n>>>>>>> y\n", "<<<<<<< x\n"] {
            let mut resumed = merge();
            resumed.resume(text);
            assert_eq!(resumed, merge());
        }
        let mut resumed = merge();
        resumed.resume(INCOMING);
        assert_eq!(resumed.pending(), 0);
    }
}
