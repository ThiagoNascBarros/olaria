//! Pontos de interrupção, que continuam existindo com o programa parado e o arquivo fechado.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakpoint {
    pub path: PathBuf,
    /// A partir de 0.
    pub line: usize,
    /// Só para quando esta expressão for verdadeira.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

/// Onde está, depois de uma edição, o código que estava em `line`.
pub fn line_after_edit(old: &str, new: &str, line: usize) -> usize {
    let (before, after) = (old.split('\n').count(), new.split('\n').count());
    let mut pairs = old.split('\n').zip(new.split('\n'));
    let mut changed = pairs.by_ref().take_while(|(old, new)| old == new).count();
    let (old_line, new_line) =
        (old.split('\n').nth(changed), new.split('\n').nth(changed).unwrap_or_default());
    // Enter no meio ou no fim de uma linha deixa o começo dela onde estava.
    if !new_line.trim().is_empty() && old_line.is_some_and(|old| old.starts_with(new_line)) {
        changed += 1;
    }
    if line < changed {
        return line;
    }
    let moved = (line + after).saturating_sub(before);
    moved.max(changed).min(after - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breakpoints_follow_their_line() {
        let text = "a\nbb\nc\nd";
        // Linha nova antes, no começo da própria linha, no meio dela e depois.
        assert_eq!(line_after_edit(text, "a\n\nbb\nc\nd", 1), 2);
        assert_eq!(line_after_edit(text, "a\nb\nb\nc\nd", 1), 1);
        assert_eq!(line_after_edit(text, "a\nb\nb\nc\nd", 2), 3);
        assert_eq!(line_after_edit(text, "a\nbb\nc\n\nd", 1), 1);
        // Linhas apagadas antes e em cima do ponto.
        assert_eq!(line_after_edit(text, "bb\nc\nd", 2), 1);
        assert_eq!(line_after_edit(text, "a\nc\nd", 1), 1);
        assert_eq!(line_after_edit(text, "a", 3), 0);
    }
}
