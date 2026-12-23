//! Parts of a patch (OLARIA-058): cuts out the chosen lines and applies only them.
//!
//! The patches here have the whole file as context, so a cut only applies to the very text it was
//! made from. Everything is in bytes: the file may not be UTF-8, and its line endings must stay.

use std::{collections::BTreeSet, ffi::OsString, ops::Range};

use super::{Change, ChangeKind, GitError, Repository, command, with_input};

/// Lines that changed with nothing unchanged among them. Numbers start at 1, end exclusive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Lines that left. Empty when lines were only added, at the place where they went.
    pub old: Range<usize>,
    /// Lines that came. Empty when lines were only removed, at the place where they were.
    pub new: Range<usize>,
}

/// The chosen lines on each side, starting at 1.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lines {
    pub old: BTreeSet<usize>,
    pub new: BTreeSet<usize>,
}

impl Lines {
    pub fn is_empty(&self) -> bool {
        self.old.is_empty() && self.new.is_empty()
    }
}

impl From<&Block> for Lines {
    fn from(block: &Block) -> Self {
        Self { old: block.old.clone().collect(), new: block.new.clone().collect() }
    }
}

/// What to do with the chosen lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineAction {
    Stage,
    Unstage,
    /// Takes them out of the file on disk.
    Discard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Context,
    Old,
    New,
}

#[derive(Debug, Clone, Copy)]
struct Line<'a> {
    kind: Kind,
    /// With its ending, unless it is a last line without one.
    text: &'a [u8],
    /// On its own side; for context, on the old one.
    number: usize,
}

struct Hunk<'a> {
    old_start: usize,
    new_start: usize,
    lines: Vec<Line<'a>>,
}

struct Patch<'a> {
    header: Vec<&'a [u8]>,
    hunks: Vec<Hunk<'a>>,
}

/// `@@ -1,3 +1,4 @@`: where each side starts.
fn starts(line: &[u8]) -> Option<(usize, usize)> {
    let text = std::str::from_utf8(line.get(..line.len().min(80))?).ok().or_else(|| {
        // The name of a method after the second `@@` may be in any encoding.
        let end = line.windows(3).rposition(|part| part == b" @@")?;
        std::str::from_utf8(&line[..end]).ok()
    })?;
    let mut parts = text.strip_prefix("@@ ")?.split(' ');
    let mut number = |sign| {
        let part = parts.next()?.strip_prefix(sign)?;
        part.split(',').next()?.parse().ok()
    };
    Some((number('-')?, number('+')?))
}

/// Reads the patch of one file. `None` when it has no lines to choose from, like a binary one.
fn parse(patch: &[u8]) -> Option<Patch<'_>> {
    let mut header = Vec::new();
    let mut hunks: Vec<Hunk> = Vec::new();
    let mut numbers = (0, 0);
    for line in patch.split_inclusive(|byte| *byte == b'\n') {
        if let Some((old_start, new_start)) = starts(line) {
            hunks.push(Hunk { old_start, new_start, lines: Vec::new() });
            numbers = (old_start, new_start);
            continue;
        }
        let Some(hunk) = hunks.last_mut() else {
            header.push(line);
            continue;
        };
        let (kind, number) = match line.first()? {
            b' ' => (Kind::Context, numbers.0),
            b'-' => (Kind::Old, numbers.0),
            b'+' => (Kind::New, numbers.1),
            // `\ No newline at end of file`, about the line before.
            b'\\' => {
                let last = hunk.lines.last_mut()?;
                last.text = last.text.strip_suffix(b"\n")?;
                continue;
            }
            _ => return None,
        };
        numbers.0 += usize::from(kind != Kind::New);
        numbers.1 += usize::from(kind != Kind::Old);
        hunk.lines.push(Line { kind, text: &line[1..], number });
    }
    (!hunks.is_empty()).then_some(Patch { header, hunks })
}

/// The blocks of changed lines of the patch of one file.
pub fn blocks(patch: &str) -> Vec<Block> {
    let Some(patch) = parse(patch.as_bytes()) else { return Vec::new() };
    let mut blocks: Vec<Block> = Vec::new();
    for hunk in &patch.hunks {
        let (mut old, mut new) = (hunk.old_start.max(1), hunk.new_start.max(1));
        let mut is_open = false;
        for line in &hunk.lines {
            if line.kind == Kind::Context {
                (old, new, is_open) = (old + 1, new + 1, false);
                continue;
            }
            if !std::mem::replace(&mut is_open, true) {
                blocks.push(Block { old: old..old, new: new..new });
            }
            match line.kind {
                Kind::Old => old += 1,
                _ => new += 1,
            }
            if let Some(block) = blocks.last_mut() {
                (block.old.end, block.new.end) = (old, new);
            }
        }
    }
    blocks
}

/// The lines of a hunk with each changed one next to the one it replaces, so choosing one line of
/// many leaves it in its place, and not after the ones that stay.
fn paired<'a>(lines: &[Line<'a>]) -> Vec<Line<'a>> {
    let mut result = Vec::with_capacity(lines.len());
    for run in lines.chunk_by(|a, b| (a.kind == Kind::Context) == (b.kind == Kind::Context)) {
        if run[0].kind == Kind::Context {
            result.extend_from_slice(run);
            continue;
        }
        let (old, new): (Vec<Line>, Vec<Line>) = run.iter().partition(|it| it.kind == Kind::Old);
        for index in 0..old.len().max(new.len()) {
            result.extend(old.get(index));
            result.extend(new.get(index));
        }
    }
    result
}

/// The patch with only the chosen lines. With `reverse`, it is to be applied backwards: what was
/// not chosen is what the file already has on the new side.
///
/// `None` when nothing was chosen.
fn cut(patch: &[u8], chosen: &Lines, reverse: bool) -> Option<Vec<u8>> {
    let patch = parse(patch)?;
    let mut body = Vec::new();
    let mut is_whole = true;
    // How many lines the hunks before left on the side the patch leads to.
    let mut shift: isize = 0;
    for hunk in &patch.hunks {
        let mut lines: Vec<Line> = Vec::new();
        for line in paired(&hunk.lines) {
            let is_chosen = match line.kind {
                Kind::Context => true,
                Kind::Old => chosen.old.contains(&line.number),
                Kind::New => chosen.new.contains(&line.number),
            };
            is_whole &= is_chosen;
            // What was not chosen stays as it is on the side the patch starts from.
            let base = if reverse { Kind::New } else { Kind::Old };
            match is_chosen {
                true => lines.push(line),
                false if line.kind == base => lines.push(Line { kind: Kind::Context, ..line }),
                false => {}
            }
        }
        if lines.iter().all(|line| line.kind == Kind::Context) {
            continue;
        }
        let (text, old, new) = write_lines(&lines, reverse);
        let moved = |start: usize| start.saturating_add_signed(shift);
        let (old_start, new_start) = match reverse {
            false => (hunk.old_start, moved(hunk.old_start)),
            true => (moved(hunk.new_start), hunk.new_start),
        };
        // An empty side starts at 0.
        let place = |start: usize, count: usize| if count == 0 { 0 } else { start.max(1) };
        let header =
            format!("@@ -{},{old} +{},{new} @@\n", place(old_start, old), place(new_start, new));
        body.extend_from_slice(header.as_bytes());
        body.extend_from_slice(&text);
        let grown = new as isize - old as isize;
        shift += if reverse { -grown } else { grown };
    }
    if body.is_empty() {
        return None;
    }
    let mut result = write_header(&patch.header, is_whole, reverse);
    result.extend_from_slice(&body);
    Some(result)
}

/// The lines in patch format, with how many there are on each side. A last line without an ending
/// gets one when other lines now come after it.
fn write_lines(lines: &[Line], reverse: bool) -> (Vec<u8>, usize, usize) {
    // The kind of the lines only on the side the patch leads to, and on the other.
    let (result, base) = if reverse { (Kind::Old, Kind::New) } else { (Kind::New, Kind::Old) };
    let mut text = Vec::new();
    let (mut old, mut new) = (0, 0);
    let mut write = |kind: Kind, line: &[u8], add_ending: bool| {
        let sign = match kind {
            Kind::Context => b' ',
            Kind::Old => b'-',
            Kind::New => b'+',
        };
        old += usize::from(kind != Kind::New);
        new += usize::from(kind != Kind::Old);
        text.push(sign);
        text.extend_from_slice(line);
        if add_ending {
            text.push(b'\n');
        } else if !line.ends_with(b"\n") {
            text.extend_from_slice(b"\n\\ No newline at end of file\n");
        }
    };
    let last = lines.iter().rposition(|line| line.kind != base);
    for (index, line) in lines.iter().enumerate() {
        let is_cut = !line.text.ends_with(b"\n") && last > Some(index);
        match line.kind {
            Kind::Context if is_cut => {
                write(base, line.text, false);
                write(result, line.text, true);
            }
            kind => write(kind, line.text, is_cut && kind == result),
        }
    }
    (text, old, new)
}

/// The header of a cut. Only the whole patch may create or delete the file, and none renames it or
/// changes its permissions.
fn write_header(header: &[&[u8]], is_whole: bool, reverse: bool) -> Vec<u8> {
    let find = |start: &[u8]| header.iter().find(|line| line.starts_with(start)).copied();
    let (old, new) = (find(b"--- ").unwrap_or_default(), find(b"+++ ").unwrap_or_default());
    let is_creation = old.starts_with(b"--- /dev/null");
    let is_deletion = new.starts_with(b"+++ /dev/null");
    // The file has to keep existing on the side the patch starts from.
    let keeps = match reverse {
        false => is_creation || (is_deletion && is_whole),
        true => is_deletion || (is_creation && is_whole),
    };
    let mut result = Vec::new();
    if keeps {
        let mode = if is_creation { &b"new file mode"[..] } else { &b"deleted file mode"[..] };
        let first = find(b"diff --git ");
        for line in [first, find(mode), Some(old), Some(new)].into_iter().flatten() {
            result.extend_from_slice(line);
        }
        return result;
    }
    // Both sides with the name the file has now.
    let (sign, name) = if is_deletion { (b'a', &old[4..]) } else { (b'b', &new[4..]) };
    let renamed = |side: u8| {
        let mut name = name.to_vec();
        if let Some(at) = name.iter().position(|byte| *byte == sign) {
            name[at] = side;
        }
        name
    };
    result.extend_from_slice(b"--- ");
    result.extend_from_slice(&renamed(b'a'));
    result.extend_from_slice(b"+++ ");
    result.extend_from_slice(&renamed(b'b'));
    result
}

impl Repository {
    /// Stages, unstages or discards only some lines of a change. `shown` is the patch the lines
    /// were chosen from: if the file is not like that any more, nothing is done.
    pub fn apply_lines(
        &self,
        change: &Change,
        action: LineAction,
        shown: &str,
        lines: &Lines,
    ) -> Result<(), GitError> {
        let staged = action == LineAction::Unstage;
        let patch = self.diff_bytes(change, staged)?;
        if String::from_utf8_lossy(&patch) != shown {
            let name = change.path.display();
            return Err(GitError::Failed(format!(
                "{name} mudou. Confira as diferenças outra vez."
            )));
        }
        let reverse = action != LineAction::Stage;
        let Some(cut) = cut(&patch, lines, reverse) else { return Ok(()) };
        let mut arguments: Vec<OsString> = vec!["apply".into(), "--whitespace=nowarn".into()];
        if action != LineAction::Discard {
            arguments.push("--cached".into());
        }
        if reverse {
            arguments.push("--reverse".into());
        }
        let mut git = command(&self.root);
        // Whatever the user's configuration, spaces count.
        git.args(["-c", "apply.ignoreWhitespace=no"]).args(arguments);
        with_input(git, &cut).map(drop)
    }

    /// Stages the change of a file that touches these lines of it, starting at 1. An empty range
    /// is the place where lines were removed.
    pub fn stage_block(&self, change: &Change, lines: Range<usize>) -> Result<(), GitError> {
        let shown = self.diff(change, false)?;
        let touches = |block: &&Block| {
            let is_near = block.new.start <= lines.end && lines.start <= block.new.end;
            match block.new.is_empty() || lines.is_empty() {
                true => is_near,
                false => block.new.start < lines.end && lines.start < block.new.end,
            }
        };
        let mut chosen = Lines::default();
        for block in blocks(&shown).iter().filter(touches) {
            let more = Lines::from(block);
            chosen.old.extend(more.old);
            chosen.new.extend(more.new);
        }
        if chosen.is_empty() {
            let name = change.path.display();
            return Err(GitError::Failed(format!("{name} não tem mais essa alteração.")));
        }
        self.apply_lines(change, LineAction::Stage, &shown, &chosen)
    }

    /// The change of a file that is not staged yet.
    pub fn unstaged_change(&self, path: &std::path::Path) -> Result<Option<Change>, GitError> {
        let Some(relative) = self.relative(path) else { return Ok(None) };
        let changes = self.status()?.changes;
        let is_it =
            |change: &Change| change.path == relative && change.kind != ChangeKind::Conflicted;
        Ok(changes.into_iter().find(is_it))
    }
}

#[cfg(test)]
mod tests {
    use super::{super::testing::Sandbox, *};

    fn lines(old: &[usize], new: &[usize]) -> Lines {
        Lines { old: old.iter().copied().collect(), new: new.iter().copied().collect() }
    }

    fn change(sandbox: &Sandbox, staged: bool) -> Change {
        let status = sandbox.repository.status().unwrap();
        let changes = if staged { status.staged } else { status.changes };
        changes.into_iter().find(|change| change.path.ends_with("a.cs")).unwrap()
    }

    fn apply(sandbox: &Sandbox, action: LineAction, lines: &Lines) {
        let change = change(sandbox, action == LineAction::Unstage);
        let shown = sandbox.repository.diff(&change, action == LineAction::Unstage).unwrap();
        sandbox.repository.apply_lines(&change, action, &shown, lines).unwrap();
    }

    fn index(sandbox: &Sandbox) -> String {
        sandbox.git(&["show", ":a.cs"])
    }

    #[test]
    fn stages_only_the_block_in_the_middle() {
        let sandbox = Sandbox::new();
        let text: String = (1..=30).map(|line| format!("linha {line}\n")).collect();
        sandbox.commit("a.cs", &text, "Início");
        let edited = text
            .replace("linha 2\n", "linha dois\n")
            .replace("linha 15\n", "linha 15\nnova\n")
            .replace("linha 29\n", "");
        sandbox.write("a.cs", &edited);
        let shown = sandbox.repository.diff(&change(&sandbox, false), false).unwrap();
        let blocks = blocks(&shown);
        assert_eq!(
            blocks,
            [
                Block { old: 2..3, new: 2..3 },
                Block { old: 16..16, new: 16..17 },
                Block { old: 29..30, new: 30..30 },
            ]
        );
        apply(&sandbox, LineAction::Stage, &Lines::from(&blocks[1]));
        assert_eq!(index(&sandbox), text.replace("linha 15\n", "linha 15\nnova\n"));

        // Taking it back, and discarding another block of the file.
        apply(&sandbox, LineAction::Unstage, &lines(&[], &[16]));
        assert_eq!(index(&sandbox), text);
        apply(&sandbox, LineAction::Discard, &Lines::from(&blocks[2]));
        let disk = std::fs::read_to_string(sandbox.path().join("a.cs")).unwrap();
        assert_eq!(
            disk,
            text.replace("linha 2\n", "linha dois\n").replace("linha 15\n", "linha 15\nnova\n")
        );
        // From the margin of the editor.
        let change = change(&sandbox, false);
        sandbox.repository.stage_block(&change, 2..3).unwrap();
        assert_eq!(index(&sandbox), text.replace("linha 2\n", "linha dois\n"));
        assert!(sandbox.repository.stage_block(&change, 25..26).is_err());
    }

    #[test]
    fn chosen_lines_stay_in_their_place() {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "1\n2\n3\n4\n5\n", "Início");
        sandbox.write("a.cs", "A\nB\nC\nD\nE\n");
        apply(&sandbox, LineAction::Stage, &lines(&[2, 4], &[2, 4]));
        assert_eq!(index(&sandbox), "1\nB\n3\nD\n5\n");
    }

    /// Every choice of lines of every kind of edit: what is staged is what was chosen, and staging
    /// the rest later leaves the file whole.
    #[test]
    fn any_choice_of_lines_applies() {
        let texts = [
            ("a\nb\nc\n", "a\nX\nc\n"),
            ("a\nb\nc", "a\nb\nc\nd\ne\n"),
            ("a\nb\nc", "a\nB\nC"),
            ("a\nb\nc\n", "x\na\nb"),
            ("a\nb\n", "a\nB\nC\nD"),
            ("a\nb\nc\nd", "A\nd\n"),
            ("a\r\nb\r\nc\r\n", "a\r\nB\r\nc\r\nd\r\n"),
            ("a\n", "b\na\nb\n"),
        ];
        for (old, new) in texts {
            let sandbox = Sandbox::new();
            sandbox.commit("a.cs", old, "Início");
            sandbox.write("a.cs", new);
            let change = change(&sandbox, false);
            let shown = sandbox.repository.diff(&change, false).unwrap();
            let all: Vec<(bool, usize)> = blocks(&shown)
                .iter()
                .flat_map(|block| {
                    let old = block.old.clone().map(|line| (true, line));
                    old.chain(block.new.clone().map(|line| (false, line))).collect::<Vec<_>>()
                })
                .collect();
            for choice in 1..(1u32 << all.len()) {
                let mut chosen = Lines::default();
                for (bit, (is_old, line)) in all.iter().enumerate() {
                    if choice & (1 << bit) != 0 {
                        let side = if *is_old { &mut chosen.old } else { &mut chosen.new };
                        side.insert(*line);
                    }
                }
                let context = format!("{old:?} → {new:?}, {chosen:?}");
                let patch = cut(shown.as_bytes(), &chosen, false).unwrap();
                let expected = {
                    let hunk = parse(shown.as_bytes()).unwrap().hunks.remove(0);
                    let kept: Vec<&[u8]> = paired(&hunk.lines)
                        .iter()
                        .filter(|line| match line.kind {
                            Kind::Context => true,
                            Kind::Old => !chosen.old.contains(&line.number),
                            Kind::New => chosen.new.contains(&line.number),
                        })
                        .map(|line| line.text)
                        .collect();
                    let last = kept.len().saturating_sub(1);
                    let mut text = Vec::new();
                    for (at, line) in kept.iter().enumerate() {
                        text.extend_from_slice(line);
                        if at < last && !line.ends_with(b"\n") {
                            text.push(b'\n');
                        }
                    }
                    String::from_utf8(text).unwrap()
                };
                let mut git = command(sandbox.path());
                git.args(["apply", "--cached"]);
                let applied = with_input(git, &patch);
                let shown_cut = String::from_utf8_lossy(&patch);
                assert!(applied.is_ok(), "{context}: {applied:?}\n{shown_cut}");
                assert_eq!(index(&sandbox), expected, "{context}\n{shown_cut}");
                sandbox.git(&["reset", "-q"]);
            }
            // All of it, forward and back.
            let whole = blocks(&shown).iter().fold(Lines::default(), |mut all, block| {
                all.old.extend(block.old.clone());
                all.new.extend(block.new.clone());
                all
            });
            apply(&sandbox, LineAction::Stage, &whole);
            assert_eq!(index(&sandbox), new);
            apply(&sandbox, LineAction::Unstage, &whole);
            assert_eq!(index(&sandbox), old);
            apply(&sandbox, LineAction::Discard, &whole);
            assert_eq!(std::fs::read_to_string(sandbox.path().join("a.cs")).unwrap(), old);
        }
    }

    #[test]
    fn new_and_deleted_files_can_be_staged_in_part() {
        let sandbox = Sandbox::new();
        sandbox.commit("b.cs", "b\n", "Início");
        sandbox.write("a.cs", "um\ndois\ntrês\n");
        apply(&sandbox, LineAction::Stage, &lines(&[], &[1, 3]));
        assert_eq!(index(&sandbox), "um\ntrês\n");
        apply(&sandbox, LineAction::Unstage, &lines(&[], &[2]));
        assert_eq!(index(&sandbox), "um\n");
        sandbox.git(&["commit", "-q", "-m", "Um"]);

        std::fs::remove_file(sandbox.path().join("a.cs")).unwrap();
        sandbox.commit("b.cs", "c\n", "Outra");
        sandbox.write("a.cs", "um\ndois\n");
        sandbox.git(&["add", "a.cs"]);
        sandbox.git(&["commit", "-q", "-m", "Dois"]);
        std::fs::remove_file(sandbox.path().join("a.cs")).unwrap();
        apply(&sandbox, LineAction::Stage, &lines(&[1], &[]));
        assert_eq!(index(&sandbox), "dois\n");
    }

    #[test]
    fn a_file_that_changed_meanwhile_is_left_alone() {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "a\nb\n", "Início");
        sandbox.write("a.cs", "A\nb\n");
        let change = change(&sandbox, false);
        let shown = sandbox.repository.diff(&change, false).unwrap();
        sandbox.write("a.cs", "A\nB\n");
        let applied = sandbox.repository.apply_lines(
            &change,
            LineAction::Discard,
            &shown,
            &lines(&[1], &[1]),
        );
        assert!(applied.is_err());
        assert_eq!(std::fs::read_to_string(sandbox.path().join("a.cs")).unwrap(), "A\nB\n");
    }

    #[test]
    fn line_endings_converted_by_git_are_kept() {
        let sandbox = Sandbox::new();
        sandbox.git(&["config", "core.autocrlf", "true"]);
        sandbox.commit("a.cs", "a\r\nb\r\nc\r\n", "Início");
        assert_eq!(index(&sandbox), "a\nb\nc\n");
        sandbox.write("a.cs", "A\r\nb\r\nC\r\n");
        apply(&sandbox, LineAction::Stage, &lines(&[1], &[1]));
        assert_eq!(index(&sandbox), "A\nb\nc\n");
        apply(&sandbox, LineAction::Discard, &lines(&[3], &[3]));
        let disk = std::fs::read_to_string(sandbox.path().join("a.cs")).unwrap();
        assert_eq!(disk, "A\r\nb\r\nc\r\n");
    }
}
