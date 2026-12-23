//! Names of the calls in the stack, as the code writes them.

/// Undoes the names the compiler makes up: `Program.<<Main>$>g__Somar|0_0()` is the local function
/// `Program.Main.Somar()`, and a lambda is `Pedido.Total.(lambda)()`.
pub fn readable(name: &str) -> String {
    let mut text = name.replace("<Main>$", "Main").replace(".<>c__DisplayClass", ".<>c");
    // The class that holds the captured variables says nothing.
    while let Some(start) = text.find(".<>c") {
        let rest = &text[start + 4..];
        let end = rest.find(|letter: char| !letter.is_ascii_digit() && letter != '_');
        text.replace_range(start..start + 4 + end.unwrap_or(rest.len()), "");
    }
    while let Some((start, length, new)) = made_up(&text) {
        text.replace_range(start..start + length, &new);
    }
    text
}

/// The first `<Outer>g__Inner|0_0`, `<Outer>b__0` or `<Outer>d__0.MoveNext`: where it is, its size
/// and what to show in its place.
fn made_up(text: &str) -> Option<(usize, usize, String)> {
    let starts = text.match_indices('<').map(|(at, _)| at);
    starts.into_iter().find_map(|start| {
        let close = start + text[start..].find('>')?;
        let outer = &text[start + 1..close];
        let rest = &text[close + 1..];
        let is_name = |letter: char| letter.is_alphanumeric() || letter == '_' || letter == '|';
        let kind = rest.get(..3)?;
        let end = rest.find(|letter| !is_name(letter)).unwrap_or(rest.len());
        let (shown, end) = match kind {
            "g__" => {
                let inner = rest[3..end].split('|').next().unwrap_or_default();
                (format!("{outer}.{inner}"), end)
            }
            "b__" => (format!("{outer}.(lambda)"), end),
            "d__" => {
                let step = ".MoveNext";
                let skipped = if rest[end..].starts_with(step) { step.len() } else { 0 };
                (outer.to_owned(), end + skipped)
            }
            _ => return None,
        };
        Some((start, close + 1 - start + end, shown))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_names_of_the_code() {
        for (raw, shown) in [
            ("Program.<Main>$(string[])", "Program.Main(string[])"),
            ("Program.<<Main>$>g__Somar|0_0()", "Program.Main.Somar()"),
            ("Pedido.<Total>g__Soma|3_1(int)", "Pedido.Total.Soma(int)"),
            ("Pedido.<>c.<Total>b__4_0(Item)", "Pedido.Total.(lambda)(Item)"),
            ("Pedido.<>c__DisplayClass5_0.<Total>b__0()", "Pedido.Total.(lambda)()"),
            ("Fila.<LerAsync>d__7.MoveNext()", "Fila.LerAsync()"),
            ("System.List<int>.Add(int)", "System.List<int>.Add(int)"),
            ("Mapa<string, List<int>>.Ler()", "Mapa<string, List<int>>.Ler()"),
        ] {
            assert_eq!(readable(raw), shown, "{raw}");
        }
    }
}
