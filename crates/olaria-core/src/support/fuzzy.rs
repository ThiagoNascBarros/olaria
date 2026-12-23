//! Fuzzy search by name, as in "Ir para arquivo" (Go to file).

/// Score of `text` for `query`, higher is better. `None` if the letters do not appear in order.
///
/// Favors consecutive letters, word starts and the file name over the folder name.
pub fn score(query: &str, text: &str) -> Option<i32> {
    matched(query, text).map(|(score, _)| score)
}

/// Like [`score`], with the positions of the matched letters (in chars of `text`), to show them
/// in bold.
pub fn matched(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let name_start = text.rfind('/').map_or(0, |slash| slash + 1);
    let name = &text[name_start..];
    let offset = text[..name_start].chars().count();
    let in_name = match_in(query, name).map(|(score, positions)| {
        (score + 100, positions.into_iter().map(|at| at + offset).collect())
    });
    in_name.or_else(|| match_in(query, text))
}

fn match_in(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let chars: Vec<char> = text.chars().collect();
    let mut best: Option<(i32, Vec<usize>)> = None;
    let mut wanted = query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase);
    let first = wanted.next()?;
    let rest: Vec<char> = wanted.collect();
    // The first letter may appear several times; each start gives a different reading.
    for start in (0..chars.len()).filter(|&at| is_same(chars[at], first)) {
        let mut score = bonus(&chars, start);
        let (mut at, mut positions) = (start, vec![start]);
        for &letter in &rest {
            // A later word start (the next capital of CamelCase) beats a letter in the middle.
            let candidates = (at + 1..chars.len()).filter(|&next| is_same(chars[next], letter));
            let mut candidates = candidates.peekable();
            let Some(&first) = candidates.peek() else { break };
            let next = match first == at + 1 {
                true => first,
                false => candidates.find(|&next| bonus(&chars, next) > 0).unwrap_or(first),
            };
            score += if next == at + 1 { 8 } else { bonus(&chars, next) - (next - at) as i32 };
            at = next;
            positions.push(next);
        }
        if positions.len() == rest.len() + 1 {
            // Every letter at a word start: the initials of a CamelCase name, like `PS`.
            let initials = positions.len() > 1 && positions.iter().all(|&at| bonus(&chars, at) > 0);
            let score =
                score - chars.len() as i32 / 4 - start as i32 + if initials { 15 } else { 0 };
            if best.as_ref().is_none_or(|(best, _)| score > *best) {
                best = Some((score, positions));
            }
        }
    }
    best
}

fn is_same(letter: char, lowercase: char) -> bool {
    letter.to_lowercase().next() == Some(lowercase)
}

fn bonus(chars: &[char], at: usize) -> i32 {
    let previous = at.checked_sub(1).map(|previous| chars[previous]);
    match previous {
        None => 10,
        Some(c) if !c.is_alphanumeric() => 8,
        Some(c) if c.is_lowercase() && chars[at].is_uppercase() => 8,
        _ => 0,
    }
}

/// The `limit` best items, from most to least similar.
pub fn rank<'a, T>(
    query: &str,
    items: &'a [T],
    text: impl Fn(&T) -> &str,
    limit: usize,
) -> Vec<&'a T> {
    let mut scored: Vec<(i32, &T)> =
        items.iter().filter_map(|item| Some((score(query, text(item))?, item))).collect();
    scored.sort_by(|(a, left), (b, right)| b.cmp(a).then_with(|| text(left).cmp(text(right))));
    scored.into_iter().take(limit).map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best<'a>(query: &str, items: &[&'a str]) -> Vec<&'a str> {
        rank(query, items, |item| item, 10).into_iter().copied().collect()
    }

    #[test]
    fn file_name_beats_folder_name() {
        let items = ["pedido/Outro.cs", "src/Pedido.cs"];
        assert_eq!(best("pedido", &items), ["src/Pedido.cs", "pedido/Outro.cs"]);
    }

    #[test]
    fn initials_find_camel_case_names() {
        let items = ["src/apostas.cs", "src/PedidoService.cs"];
        assert_eq!(best("ps", &items)[0], "src/PedidoService.cs");
    }

    #[test]
    fn letters_out_of_order_do_not_match() {
        assert_eq!(score("sp", "PS.cs"), None);
        assert!(score("", "qualquer").is_none());
    }

    #[test]
    fn initials_are_the_matched_letters() {
        let (_, positions) = matched("PS", "PedidoServico").unwrap();
        assert_eq!(positions, [0, 6]);
        let (_, positions) = matched("ps", "src/PedidoServico.cs").unwrap();
        assert_eq!(positions, [4, 10]);
        let names = ["Pessoa", "PedidoServico"];
        assert_eq!(rank("PS", &names, |name| name, 2)[0], &"PedidoServico");
    }

    #[test]
    fn accents_and_case_are_handled() {
        assert!(score("ação", "src/AÇÃO.cs").is_some());
    }
}
