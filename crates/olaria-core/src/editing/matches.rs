//! Cursors at other occurrences of the selected text: `Shift+Alt+.`, `Shift+Alt+;` and
//! `Ctrl+K, Ctrl+D` in Visual Studio.

use std::ops::Range;

use crate::editing::line_ops::Sel;

/// Letters, digits and `_`, the characters of a C# identifier.
pub fn is_word_char(char: char) -> bool {
    char.is_alphanumeric() || char == '_'
}

/// The identifier around a position, if there is one.
pub fn word_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let before = text[..offset].char_indices().rev().take_while(|(_, char)| is_word_char(*char));
    let start = before.last().map_or(offset, |(at, _)| at);
    let after = text[offset..].char_indices().take_while(|(_, char)| is_word_char(*char));
    let end = after.last().map_or(offset, |(at, char)| offset + at + char.len_utf8());
    (start < end).then_some(start..end)
}

fn is_whole_word(text: &str, range: &Range<usize>) -> bool {
    let before = text[..range.start].chars().next_back();
    let after = text[range.end..].chars().next();
    !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
}

/// Every occurrence of `needle`, with exact case.
fn occurrences<'a>(
    text: &'a str,
    needle: &'a str,
    whole_word: bool,
) -> impl Iterator<Item = Range<usize>> + 'a {
    text.match_indices(needle)
        .map(|(at, _)| at..at + needle.len())
        .filter(move |range| !whole_word || is_whole_word(text, range))
}

/// `Shift+Alt+.`: with only a cursor, selects the word under it; otherwise adds the next
/// occurrence of the last selection's text after it, going around at the end. `sels` are in the
/// order they were added. `None` when there is nothing new to add.
pub fn next_match(text: &str, sels: &[Sel], whole_word: bool) -> Option<Vec<Sel>> {
    let last = sels.last()?;
    if last.is_empty() {
        let word = word_at(text, last.head)?;
        let mut result = sels[..sels.len() - 1].to_vec();
        result.push(Sel::new(word.start, word.end));
        return Some(result);
    }
    let needle = &text[last.range()];
    let taken = |range: &Range<usize>| {
        sels.iter().any(|sel| sel.start() < range.end && range.start < sel.end())
    };
    let after = occurrences(text, needle, whole_word).filter(|range| range.start >= last.end());
    let before = occurrences(text, needle, whole_word).filter(|range| range.start < last.end());
    let found = after.chain(before).find(|range| !taken(range))?;
    let mut result = sels.to_vec();
    result.push(Sel::new(found.start, found.end));
    Some(result)
}

/// `Ctrl+K, Ctrl+D`: like [`next_match`], but drops the last occurrence in favor of the next.
pub fn skip_match(text: &str, sels: &[Sel], whole_word: bool) -> Option<Vec<Sel>> {
    let last = sels.last()?;
    if last.is_empty() {
        return next_match(text, sels, whole_word);
    }
    let mut result = next_match(text, sels, whole_word)?;
    result.remove(sels.len() - 1);
    Some(result)
}

/// `Shift+Alt+;`: a selection at every occurrence of the last selection's text, or of the word
/// under the cursor (then as a whole word). Empty when there is nothing to look for.
pub fn all_matches(text: &str, sels: &[Sel], whole_word: bool) -> Vec<Sel> {
    let Some(last) = sels.last() else { return Vec::new() };
    let (needle, whole_word) = match last.is_empty() {
        true => match word_at(text, last.head) {
            Some(word) => (&text[word], true),
            None => return Vec::new(),
        },
        false => (&text[last.range()], whole_word),
    };
    occurrences(text, needle, whole_word).map(|range| Sel::new(range.start, range.end)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranges(sels: &[Sel]) -> Vec<Range<usize>> {
        sels.iter().map(Sel::range).collect()
    }

    #[test]
    fn first_press_selects_the_word_under_the_cursor() {
        let text = "var total = total + 1;";
        let result = next_match(text, &[Sel::cursor(6)], true).unwrap();
        assert_eq!(result, [Sel::new(4, 9)]);
    }

    #[test]
    fn next_skips_parts_of_other_words_and_goes_around() {
        let text = "total subtotal total\ntotal";
        let first = next_match(text, &[Sel::new(15, 20)], true).unwrap();
        assert_eq!(ranges(&first), [15..20, 21..26]);
        let second = next_match(text, &first, true).unwrap();
        assert_eq!(ranges(&second), [15..20, 21..26, 0..5]);
        assert_eq!(next_match(text, &second, true), None);
    }

    #[test]
    fn selected_text_matches_inside_words() {
        let text = "total subtotal";
        let result = next_match(text, &[Sel::new(0, 5)], false).unwrap();
        assert_eq!(ranges(&result), [0..5, 9..14]);
    }

    #[test]
    fn case_must_match() {
        assert_eq!(next_match("Item item", &[Sel::new(0, 4)], false), None);
    }

    #[test]
    fn skip_replaces_the_last_occurrence() {
        let text = "a x a x a";
        let sels = [Sel::new(0, 1), Sel::new(4, 5)];
        let result = skip_match(text, &sels, true).unwrap();
        assert_eq!(ranges(&result), [0..1, 8..9]);
    }

    #[test]
    fn all_occurrences_of_the_word_under_the_cursor() {
        let text = "int count = 0; count++; recount(count);";
        let result = all_matches(text, &[Sel::cursor(5)], false);
        assert_eq!(ranges(&result), [4..9, 15..20, 32..37]);
    }

    #[test]
    fn identifier_rule_includes_underscore_and_accents() {
        let text = "_valor ação";
        assert_eq!(word_at(text, 2), Some(0..6));
        assert_eq!(word_at(text, 8), Some(7..13));
        assert_eq!(word_at("a + b", 2), None);
    }
}
