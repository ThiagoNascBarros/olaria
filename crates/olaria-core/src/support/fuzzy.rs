//! Busca aproximada por nome, como em "Ir para arquivo".

/// Nota de `text` para `query`, maior é melhor. `None` se as letras não aparecem na ordem.
///
/// Valoriza letras seguidas, começo de palavra e o nome do arquivo em relação ao da pasta.
pub fn score(query: &str, text: &str) -> Option<i32> {
    let name_start = text.rfind('/').map_or(0, |slash| slash + 1);
    let name = &text[name_start..];
    match_in(query, name).map(|score| score + 100).or_else(|| match_in(query, text))
}

fn match_in(query: &str, text: &str) -> Option<i32> {
    let chars: Vec<char> = text.chars().collect();
    let mut best = None;
    let mut wanted = query.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase);
    let first = wanted.next()?;
    let rest: Vec<char> = wanted.collect();
    // A primeira letra pode aparecer várias vezes; cada começo dá uma leitura diferente.
    for start in (0..chars.len()).filter(|&at| is_same(chars[at], first)) {
        let mut score = bonus(&chars, start);
        let (mut at, mut found) = (start, 0);
        for &letter in &rest {
            let Some(next) = (at + 1..chars.len()).find(|&next| is_same(chars[next], letter))
            else {
                break;
            };
            score += if next == at + 1 { 8 } else { bonus(&chars, next) - (next - at) as i32 };
            (at, found) = (next, found + 1);
        }
        if found == rest.len() {
            best = best.max(Some(score - chars.len() as i32 / 4 - start as i32));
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

/// Os `limit` melhores itens, do mais para o menos parecido.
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
    fn accents_and_case_are_handled() {
        assert!(score("ação", "src/AÇÃO.cs").is_some());
    }
}
