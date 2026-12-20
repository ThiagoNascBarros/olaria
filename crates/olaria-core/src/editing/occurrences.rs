//! Places in the text that the editor highlights: the word under the cursor and spaces at the end
//! of lines.

use std::ops::Range;

/// Most occurrences highlighted at once; past this, a common word would cost more than it helps.
pub const MAX_OCCURRENCES: usize = 2000;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The identifier around `offset`, also when the cursor is right after it. Numbers alone do not
/// count.
pub fn word_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let offset = offset.min(text.len());
    if !text.is_char_boundary(offset) {
        return None;
    }
    let start = text[..offset].char_indices().rev().take_while(|(_, c)| is_word(*c)).last();
    let start = start.map_or(offset, |(at, _)| at);
    let end = offset
        + text[offset..].chars().take_while(|c| is_word(*c)).map(char::len_utf8).sum::<usize>();
    let word = &text[start..end];
    let starts_like_name = word.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_');
    (start < end && starts_like_name).then_some(start..end)
}

/// Every whole-word occurrence of `word`, case-sensitive, in order.
pub fn occurrences(text: &str, word: &str) -> Vec<Range<usize>> {
    if word.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (start, _) in text.match_indices(word) {
        let end = start + word.len();
        let before = text[..start].chars().next_back();
        let after = text[end..].chars().next();
        if !before.is_some_and(is_word) && !after.is_some_and(is_word) {
            found.push(start..end);
            if found.len() == MAX_OCCURRENCES {
                break;
            }
        }
    }
    found
}

/// The occurrence after (or before) the one at the cursor, going around at the ends.
pub fn step(ranges: &[Range<usize>], cursor: usize, forward: bool) -> Option<Range<usize>> {
    if ranges.is_empty() {
        return None;
    }
    let index = match forward {
        true => ranges.iter().position(|range| range.start > cursor).unwrap_or(0),
        false => {
            // The occurrence holding the cursor is the current one; go to the one before it.
            let current = ranges.iter().rposition(|range| range.start <= cursor);
            match current {
                Some(0) | None => ranges.len() - 1,
                Some(ix) => ix - 1,
            }
        }
    };
    ranges.get(index).cloned()
}

/// Spaces and tabs before the end of each line, in bytes.
pub fn trailing_whitespace(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        let body = body.strip_suffix('\r').unwrap_or(body);
        let kept = body.trim_end_matches([' ', '\t']).len();
        if kept < body.len() {
            found.push(start + kept..start + body.len());
        }
        start += line.len();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_is_found_from_inside_or_right_after_it() {
        let text = "var nome = nome2 + 42;";
        assert_eq!(word_at(text, 5), Some(4..8));
        assert_eq!(word_at(text, 8), Some(4..8));
        assert_eq!(word_at(text, 4), Some(4..8));
        assert_eq!(word_at(text, 9), None);
        assert_eq!(word_at(text, 20), None, "números não são símbolos");
        assert_eq!(word_at("ação", 3), Some(0..6));
    }

    #[test]
    fn only_whole_words_match() {
        let text = "nome nomes _nome nome\nnome";
        assert_eq!(occurrences(text, "nome"), [0..4, 17..21, 22..26]);
        assert!(occurrences(text, "").is_empty());
    }

    #[test]
    fn stepping_goes_around() {
        let ranges = [2..4, 10..12, 20..22];
        assert_eq!(step(&ranges, 3, true), Some(10..12));
        assert_eq!(step(&ranges, 20, true), Some(2..4));
        assert_eq!(step(&ranges, 11, false), Some(2..4));
        assert_eq!(step(&ranges, 2, false), Some(20..22));
        assert_eq!(step(&[], 0, true), None);
    }

    #[test]
    fn trailing_spaces_stop_before_the_line_end() {
        let text = "a  \r\nb\n\t \nc ";
        assert_eq!(trailing_whitespace(text), [1..3, 7..9, 11..12]);
    }
}
