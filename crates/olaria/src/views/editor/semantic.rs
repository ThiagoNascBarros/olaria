//! Semantic colors of a code tab (OLARIA-041): types, methods, fields, parameters and locals in
//! their own colors, over the syntax colors.
//!
//! The kit has a provider for these tokens, but it knows neither the modifiers (obsolete is drawn
//! with a line through it) nor colors outside its theme, so they are text decorations here.

use std::{ops::Range, rc::Rc, time::Duration};

use anyhow::Result;
use gpui_kit::{
    App, Context, HighlightStyle, StrikethroughStyle, Task, UnderlineStyle,
    component::input::{Rope, RopeExt as _, TextDecoration, TextDecorationCollection},
    px,
};
use olaria_core::language::semantic::SemanticToken;

use super::{DocumentPanel, visuals::line_window};
use crate::theme::{is_dark, semantic_color};

/// Pause after typing before the colors are asked again. Until then they move with the text.
const EDIT_DELAY: Duration = Duration::from_millis(150);

/// Who knows what each name is, like Roslyn for C#.
pub trait SemanticSource {
    /// The tokens of these lines. `None` when it cannot answer now, like before the server starts.
    fn semantic_tokens(
        &self,
        text: &Rope,
        lines: Range<usize>,
        cx: &mut App,
    ) -> Option<Task<Result<Vec<SemanticToken>>>>;
}

/// The colors a tab has now.
pub struct SemanticState {
    source: Option<Rc<dyn SemanticSource>>,
    marks: Option<TextDecorationCollection>,
    /// Lines colored, or being colored.
    lines: Range<usize>,
    lookup: Task<()>,
}

impl SemanticState {
    pub(super) fn new() -> Self {
        Self { source: None, marks: None, lines: 0..0, lookup: Task::ready(()) }
    }
}

/// The decorations of `tokens`, which are in the order of the text.
pub fn token_marks(text: &Rope, tokens: &[SemanticToken], dark: bool) -> Vec<TextDecoration> {
    let mut marks = Vec::with_capacity(tokens.len());
    // Tokens of the same line share its text.
    let mut current: Option<(u32, usize, String)> = None;
    for token in tokens {
        if token.line as usize >= text.lines_len() {
            break;
        }
        if current.as_ref().is_none_or(|(line, ..)| *line != token.line) {
            let row = token.line as usize;
            current =
                Some((token.line, text.line_start_offset(row), text.slice_line(row).to_string()));
        }
        let Some((_, start, line)) = &current else { continue };
        let range = utf16_range(line, token.start, token.start.saturating_add(token.length));
        if range.is_empty() {
            continue;
        }
        let style = HighlightStyle {
            color: token.class.map(|class| semantic_color(class, dark)),
            strikethrough: token
                .deprecated
                .then(|| StrikethroughStyle { thickness: px(1.), color: None }),
            underline: token.reassigned.then(|| UnderlineStyle {
                thickness: px(1.),
                color: None,
                wavy: false,
            }),
            ..Default::default()
        };
        marks.push(TextDecoration::new(start + range.start..start + range.end, style));
    }
    marks
}

/// UTF-16 columns to bytes of the line.
fn utf16_range(line: &str, start: u32, end: u32) -> Range<usize> {
    let (mut units, mut from, mut to) = (0, None, line.len());
    for (at, c) in line.char_indices() {
        if from.is_none() && units >= start {
            from = Some(at);
        }
        if units >= end {
            to = at;
            break;
        }
        units += c.len_utf16() as u32;
    }
    from.unwrap_or(line.len())..to
}

impl DocumentPanel {
    /// Who colors this tab by meaning, or `None` to leave only the syntax colors.
    pub fn set_semantic_source(
        &mut self,
        source: Option<Rc<dyn SemanticSource>>,
        cx: &mut Context<Self>,
    ) {
        self.semantic.source = source;
        self.schedule_semantic(Duration::ZERO, cx);
    }

    /// Ranges with a semantic color, for the tests.
    pub fn semantic_ranges(&self, cx: &App) -> Vec<Range<usize>> {
        self.semantic.marks.as_ref().map(|marks| marks.get_ranges(cx)).unwrap_or_default()
    }

    /// The server knows more than before, or the theme changed.
    pub fn refresh_semantic(&mut self, cx: &mut Context<Self>) {
        self.schedule_semantic(Duration::ZERO, cx);
    }

    pub(super) fn semantic_after_edit(&mut self, cx: &mut Context<Self>) {
        self.schedule_semantic(EDIT_DELAY, cx);
    }

    /// The view may have scrolled past the colored lines.
    pub(super) fn semantic_after_scroll(&mut self, cx: &mut Context<Self>) {
        if self.semantic.source.is_none() {
            return;
        }
        let wanted = self.semantic_window(cx);
        let colored = &self.semantic.lines;
        if wanted.start < colored.start || wanted.end > colored.end {
            self.schedule_semantic(Duration::ZERO, cx);
        }
    }

    fn semantic_window(&self, cx: &App) -> Range<usize> {
        let editor = self.editor.read(cx);
        let lines = editor.text().lines_len();
        line_window(editor.visible_row_range().unwrap_or(0..lines.min(100)), lines)
    }

    fn schedule_semantic(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let Some(source) = self.semantic.source.clone() else {
            self.semantic.lookup = Task::ready(());
            self.semantic.lines = 0..0;
            if let Some(marks) = &self.semantic.marks {
                marks.clear(cx);
            }
            return;
        };
        self.semantic.lines = self.semantic_window(cx);
        self.semantic.lookup = cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let asked = this.update(cx, |this, cx| {
                let text = this.editor.read(cx).text().clone();
                let lines = this.semantic_window(cx);
                this.semantic.lines = lines.clone();
                Some((source.semantic_tokens(&text, lines, cx)?, text))
            });
            let Some((task, text)) = asked.ok().flatten() else { return };
            let Ok(tokens) = task.await else { return };
            this.update(cx, |this, cx| {
                // Another request is on its way for the new text.
                if *this.editor.read(cx).text() == text {
                    let marks = token_marks(&text, &tokens, is_dark(cx));
                    this.set_semantic_marks(marks, cx);
                }
            })
            .ok();
        });
    }

    fn set_semantic_marks(&mut self, marks: Vec<TextDecoration>, cx: &mut Context<Self>) {
        match &self.semantic.marks {
            Some(collection) => collection.set(marks, cx),
            None => {
                let collection = self
                    .editor
                    .update(cx, |editor, cx| editor.create_decorations_collection(marks, cx));
                self.semantic.marks = Some(collection);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use olaria_core::language::semantic::TokenClass;

    use super::*;

    fn token(line: u32, start: u32, length: u32, class: Option<TokenClass>) -> SemanticToken {
        SemanticToken { line, start, length, class, deprecated: false, reassigned: false }
    }

    #[test]
    fn columns_count_utf16_units() {
        let text = Rope::from("é = 1;\n\"😀\" + nome;");
        let tokens =
            [token(0, 0, 1, Some(TokenClass::Local)), token(1, 7, 4, Some(TokenClass::Parameter))];
        let marks = token_marks(&text, &tokens, true);
        let found: Vec<_> =
            marks.iter().map(|mark| text.slice(mark.range.clone()).to_string()).collect();
        assert_eq!(found, ["é", "nome"]);
        assert_eq!(marks[0].style.color, Some(semantic_color(TokenClass::Local, true)));
    }

    #[test]
    fn obsolete_gets_a_line_through_and_keeps_the_syntax_color() {
        let text = Rope::from("Antigo();");
        let marks = token_marks(
            &text,
            &[SemanticToken { deprecated: true, ..token(0, 0, 6, None) }],
            false,
        );
        assert!(marks[0].style.strikethrough.is_some());
        assert_eq!(marks[0].style.color, None);
    }

    #[test]
    fn tokens_past_the_text_are_ignored() {
        let text = Rope::from("a");
        let tokens =
            [token(0, 5, 3, Some(TokenClass::Class)), token(9, 0, 1, Some(TokenClass::Class))];
        assert!(token_marks(&text, &tokens, false).is_empty());
    }
}
