use super::*;

/// Text with `|` for a cursor and `[`, `]` around a selection (cursor at `]`), or `]`, `[` for a
/// selection with the cursor at its start.
pub(crate) fn parse(marked: &str) -> (String, Vec<Sel>) {
    let mut text = String::new();
    let mut sels = Vec::new();
    let mut open: Option<(usize, bool)> = None;
    for char in marked.chars() {
        match char {
            '|' => sels.push(Sel::cursor(text.len())),
            '[' => match open.take() {
                Some((start, true)) => sels.push(Sel::new(text.len(), start)),
                _ => open = Some((text.len(), false)),
            },
            ']' => match open.take() {
                Some((start, false)) => sels.push(Sel::new(start, text.len())),
                _ => open = Some((text.len(), true)),
            },
            _ => text.push(char),
        }
    }
    (text, sels)
}

pub(crate) fn render(text: &str, sels: &[Sel]) -> String {
    let mut marks: Vec<(usize, char)> = Vec::new();
    for sel in sels {
        match (sel.is_empty(), sel.reversed()) {
            (true, _) => marks.push((sel.head, '|')),
            (false, false) => marks.extend([(sel.anchor, '['), (sel.head, ']')]),
            (false, true) => marks.extend([(sel.head, ']'), (sel.anchor, '[')]),
        }
    }
    marks.sort_by_key(|(at, _)| *at);
    let mut result = String::new();
    let mut at = 0;
    for (offset, mark) in marks {
        result.push_str(&text[at..offset]);
        result.push(mark);
        at = offset;
    }
    result.push_str(&text[at..]);
    result
}

/// Runs a command on marked text and returns the marked result.
pub(crate) fn run(marked: &str, command: impl Fn(&str, &[Sel]) -> EditPlan) -> String {
    let (text, sels) = parse(marked);
    let plan = command(&text, &sels);
    for pair in plan.edits.windows(2) {
        assert!(pair[0].0.end <= pair[1].0.start, "edits overlap: {:?}", plan.edits);
    }
    let after = plan.apply(&text);
    let mut sels = plan.selections.clone();
    sels.sort_by_key(Sel::start);
    render(&after, &sels)
}

fn check(cases: &[(&str, &str)], command: impl Fn(&str, &[Sel]) -> EditPlan) {
    for (before, expected) in cases {
        assert_eq!(run(before, &command), *expected, "from {before:?}");
    }
}

#[test]
fn duplicate_lines_and_selections() {
    check(
        &[
            ("a|b\ncd\n", "ab\na|b\ncd\n"),
            // Last line without a line break.
            ("ab\nc|d", "ab\ncd\nc|d"),
            ("[ab]c\n", "ab[ab]c\n"),
            // Two cursors on the same line duplicate it once.
            ("|a|b\n", "ab\n|a|b\n"),
            // Cursors on different lines duplicate each one.
            ("a|\nb|\n", "a\na|\nb\nb|\n"),
            ("x|\r\ny\r\n", "x\r\nx|\r\ny\r\n"),
        ],
        duplicate,
    );
}

#[test]
fn move_lines_up_and_down() {
    let up = |text: &str, sels: &[Sel]| move_lines(text, sels, true);
    let down = |text: &str, sels: &[Sel]| move_lines(text, sels, false);
    check(
        &[
            ("a\nb|\nc\n", "b|\na\nc\n"),
            ("a\nb\nc|", "a\nc|\nb"),
            ("a\n[b\nc]\nd\n", "[b\nc]\na\nd\n"),
            // Stops at the first line.
            ("a|\nb\n", "a|\nb\n"),
            ("a\nb|\nc\nd|\n", "b|\na\nd|\nc\n"),
            ("\ta\r\n\tb|\r\n", "\tb|\r\n\ta\r\n"),
        ],
        up,
    );
    check(
        &[
            ("a|\nb\nc\n", "b\na|\nc\n"),
            ("a\nb|\nc", "a\nc\nb|"),
            // Stops at the last line, even if only one of the cursors is there.
            ("a|\nb\nc|", "a|\nb\nc|"),
            // A selection that ends at the start of a line does not take it along.
            ("[a\n]b\nc\n", "b\n[a\n]c\n"),
        ],
        down,
    );
}

#[test]
fn delete_and_cut_lines() {
    check(
        &[
            ("a\nb|b\nc\n", "a\n|c\n"),
            ("a\nb|b", "|a"),
            ("a\n[b\nc]\nd", "a\n|d"),
            ("|only", "|"),
            ("a|\nb\nc|\n", "|b\n|"),
        ],
        delete_lines,
    );
    let (text, sels) = parse("a\nb|b\nc");
    let (_, clipboard) = cut_lines(&text, &sels);
    assert_eq!(clipboard, "bb\n");
    let (text, sels) = parse("a\nb|b");
    assert_eq!(cut_lines(&text, &sels).1, "bb\n");
}

#[test]
fn paste_cut_lines_above_the_cursor() {
    let paste = |text: &str, sels: &[Sel]| paste_lines(text, sels, "x\n");
    check(&[("a\nb|b\n", "a\nx\nb|b\n"), ("a|\r\nb\r\n", "x\r\na|\r\nb\r\n")], paste);
}

#[test]
fn open_a_line_above_or_below() {
    let spaces = Indent { use_tabs: false, width: 4 };
    let below = move |text: &str, sels: &[Sel]| open_line(text, sels, false, &spaces);
    let above = move |text: &str, sels: &[Sel]| open_line(text, sels, true, &spaces);
    check(
        &[
            ("    a|b\nc\n", "    ab\n    |\nc\n"),
            ("if (x) {|\n}", "if (x) {\n    |\n}"),
            ("a|\r\n", "a\r\n|\r\n"),
            ("a|\nb|\n", "a\n|\nb\n|\n"),
        ],
        below,
    );
    check(&[("x\n\tab|\n", "x\n\t|\n\tab\n")], above);
    let tabs = Indent { use_tabs: true, width: 4 };
    assert_eq!(run("{|", |text, sels| open_line(text, sels, false, &tabs)), "{\n\t|");
}

#[test]
fn change_case_of_selections_and_characters() {
    let upper = |text: &str, sels: &[Sel]| change_case(text, sels, true);
    let lower = |text: &str, sels: &[Sel]| change_case(text, sels, false);
    check(&[("[abc] d|e", "[ABC] d|E"), ("ação|", "ação|"), ("|ç", "|Ç")], upper);
    check(&[("]ABC[", "]abc[")], lower);
}

#[test]
fn join_lines_with_one_space() {
    check(
        &[
            ("a|\n    b\nc", "a| b\nc"),
            ("[a\n  b\n  c]\nd", "[a b c]\nd"),
            ("a  |\n\nb", "a|\nb"),
            ("last|", "last|"),
            ("a|\r\n\tb\r\n", "a| b\r\n"),
        ],
        join_lines,
    );
}

#[test]
fn single_edit_covers_all_edits_and_is_never_empty() {
    let (text, sels) = parse("|a\nb\n|c");
    let plan = duplicate(&text, &sels);
    let (range, new_text) = plan.as_single_edit(&text).unwrap();
    let mut result = text.clone();
    result.replace_range(range.clone(), &new_text);
    assert_eq!(result, plan.apply(&text));
    assert!(!range.is_empty());

    let plan = EditPlan { edits: vec![(1..1, "x".into())], selections: Vec::new() };
    assert_eq!(plan.as_single_edit("ab"), Some((1..2, "xb".into())));
    assert_eq!(plan.as_single_edit("a"), Some((0..1, "ax".into())));
    assert_eq!(EditPlan::default().as_single_edit("a"), None);
}

#[test]
fn offsets_follow_the_edits() {
    let edits = vec![(2..2, "//".to_owned()), (5..7, String::new())];
    assert_eq!(map_offset(&edits, 2, true), 4);
    assert_eq!(map_offset(&edits, 2, false), 2);
    assert_eq!(map_offset(&edits, 6, false), 7);
    assert_eq!(map_offset(&edits, 9, false), 9);
}
