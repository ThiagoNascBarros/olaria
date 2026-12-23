//! Editor integration: gutter marks, inline values and hover.

use std::{ops::Range, path::PathBuf, rc::Rc};

use gpui_kit::{
    App, Task, WeakEntity, Window,
    assets::IconNamed as _,
    component::input::{
        HoverProvider, InlayHintProvider, LineDecoration, LineDecorationProvider, Rope,
        RopeExt as _,
    },
};
use lsp_types::{Hover, HoverContents, InlayHint, InlayHintLabel, MarkupContent, MarkupKind};

use super::{Debugger, Stopped, Variable};
use crate::{assets::AppIcon, theme::accents, views::editor::DocumentPanel};

/// Path of the document now. It changes when the file is renamed or moved, so the decorations
/// ask the tab instead of keeping the path from when it was opened.
fn document_path(panel: &WeakEntity<DocumentPanel>, cx: &App) -> Option<PathBuf> {
    let panel = panel.upgrade()?;
    Some(panel.read(cx).document().path().to_path_buf())
}

/// Breakpoints and the current line in the editor gutter.
pub(super) struct Marks {
    pub(super) debugger: WeakEntity<Debugger>,
    pub(super) panel: WeakEntity<DocumentPanel>,
}

impl LineDecorationProvider for Marks {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let Some(path) = document_path(&self.panel, cx) else { return Vec::new() };
        let Some(debugger) = self.debugger.upgrade() else { return Vec::new() };
        let debugger = debugger.read(cx);
        let current = debugger
            .stopped()
            .and_then(Stopped::location)
            .filter(|(at, _)| *at == path)
            .map(|(_, line)| *line as usize);
        let colors = accents(cx);
        let mut marks: Vec<_> = debugger
            .breakpoints
            .iter()
            .filter(|point| point.path == path && rows.contains(&point.line))
            .filter(|point| current != Some(point.line))
            .map(|point| {
                LineDecoration::new(point.line)
                    .with_gutter_icon(AppIcon::Breakpoint.path(), colors.breakpoint)
                    .with_background(colors.breakpoint.opacity(0.10))
            })
            .collect();
        if let Some(line) = current.filter(|line| rows.contains(line)) {
            marks.push(
                LineDecoration::new(line)
                    .with_gutter_icon(AppIcon::CurrentLine.path(), colors.current_line)
                    .with_background(colors.current_line.opacity(0.22)),
            );
        }
        marks
    }

    fn has_gutter_icons(&self) -> bool {
        true
    }
}

/// Variable values inline in the code, while the program is stopped, with the hints of the
/// language.
pub(super) struct Values {
    pub(super) debugger: WeakEntity<Debugger>,
    pub(super) panel: WeakEntity<DocumentPanel>,
    pub(super) inner: Option<Rc<dyn HoverProvider>>,
    pub(super) hints: Option<Rc<dyn InlayHintProvider>>,
}

impl InlayHintProvider for Values {
    fn inlay_hints(
        &self,
        text: &Rope,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Vec<InlayHint>>> {
        let values = self.value_hints(text, cx);
        let Some(hints) = &self.hints else { return Task::ready(Ok(values)) };
        let hints = hints.inlay_hints(text, range, window, cx);
        cx.spawn(async move |_| {
            let mut hints = hints.await.unwrap_or_default();
            hints.extend(values);
            Ok(hints)
        })
    }
}

impl Values {
    fn value_hints(&self, text: &Rope, cx: &App) -> Vec<InlayHint> {
        let Some(path) = document_path(&self.panel, cx) else { return Vec::new() };
        let Some(debugger) = self.debugger.upgrade() else { return Vec::new() };
        let Some(stopped) = debugger.read(cx).stopped() else { return Vec::new() };
        let Some((_, line)) = stopped.location().filter(|(at, _)| *at == path) else {
            return Vec::new();
        };
        let source = text.to_string();
        let hints = inline_values(&source, *line as usize, &stopped.locals);
        let hints = hints.into_iter().map(|(row, label)| InlayHint {
            position: text.offset_to_position(text.line_end_offset(row)),
            label: InlayHintLabel::String(label),
            kind: None,
            text_edits: None,
            tooltip: None,
            padding_left: Some(true),
            padding_right: None,
            data: None,
        });
        hints.collect()
    }
}

/// Which line to show each value on: the closest one, going up, that mentions the variable.
///
/// shortcut: searches the text within 60 lines; finding where the method starts needs the C# tree.
pub(super) fn inline_values(
    source: &str,
    current: usize,
    variables: &[Variable],
) -> Vec<(usize, String)> {
    let lines: Vec<_> = source.split('\n').take(current + 1).collect();
    let mut found: Vec<(usize, String)> = Vec::new();
    for variable in variables {
        let mut rows = lines.iter().enumerate().rev().take(60);
        let Some((row, _)) = rows.find(|(_, line)| mentions(line, &variable.name)) else {
            continue;
        };
        let value: String = variable.value.chars().take(60).collect();
        let label = format!("{}: {value}", variable.name);
        match found.iter_mut().find(|(other, _)| *other == row) {
            Some((_, labels)) => *labels = format!("{labels}   {label}"),
            None => found.push((row, label)),
        }
    }
    found
}

/// Whether the line mentions the name as a whole word, and not as a member of another object.
pub(super) fn mentions(line: &str, name: &str) -> bool {
    let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
    line.match_indices(name).any(|(start, _)| {
        let before = line[..start].chars().next_back();
        let after = line[start + name.len()..].chars().next();
        !before.is_some_and(|letter| is_word(letter) || letter == '.')
            && !after.is_some_and(is_word)
    })
}

/// Expression under the pointer, with the path to its left: in `pedido.Itens`, pointing at `Itens`
/// evaluates both.
pub(super) fn expression_at(line: &str, column: usize) -> Option<(Range<usize>, &str)> {
    let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
    let end =
        column + line.get(column..)?.find(|letter| !is_word(letter)).unwrap_or(line.len() - column);
    let start = line[..end]
        .rfind(|letter| !is_word(letter) && letter != '.')
        .map_or(0, |start| start + line[start..].chars().next().map_or(1, char::len_utf8));
    let text = line[start..end].trim_start_matches('.');
    let first = text.chars().next()?;
    (!first.is_numeric()).then_some((end - text.len()..end, text))
}

impl HoverProvider for Values {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Option<Hover>>> {
        let fallback = match &self.inner {
            Some(inner) => inner.hover(text, offset, window, cx),
            None => Task::ready(Ok(None)),
        };
        let source = text.to_string();
        let start = source[..offset].rfind('\n').map_or(0, |end| end + 1);
        let line = source[start..].split('\n').next().unwrap_or_default();
        let Some((range, expression)) = expression_at(line, offset - start) else {
            return fallback;
        };
        let evaluating = self
            .debugger
            .upgrade()
            .and_then(|debugger| debugger.read(cx).evaluate(expression, "hover"));
        let Some(evaluating) = evaluating else { return fallback };
        let expression = expression.to_owned();
        let range = lsp_types::Range::new(
            text.offset_to_position(start + range.start),
            text.offset_to_position(start + range.end),
        );
        cx.spawn(async move |_| {
            let Ok(variable) = evaluating.await else { return fallback.await };
            let value =
                format!("```csharp\n{expression} = {}\n```\n{}", variable.value, variable.kind);
            let contents =
                HoverContents::Markup(MarkupContent { kind: MarkupKind::Markdown, value });
            Ok(Some(Hover { contents, range: Some(range) }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expression_includes_the_path_to_the_member() {
        let line = "    var n = pedido.Itens.Count + 10;";
        let at = |text: &str| line.find(text).unwrap();
        assert_eq!(expression_at(line, at("Itens")).unwrap().1, "pedido.Itens");
        assert_eq!(expression_at(line, at("edido")).unwrap().1, "pedido");
        assert_eq!(expression_at(line, at("10")), None);
        assert_eq!(expression_at(line, at(" +")).unwrap().1, "pedido.Itens.Count");
        assert_eq!(expression_at("", 0), None);
    }

    #[test]
    fn values_go_to_the_closest_mention_above() {
        let variable = |name: &str, value: &str| Variable {
            name: name.into(),
            value: value.into(),
            kind: String::new(),
            reference: 0,
        };
        let source = "int a = 1;\nint b = a;\nx.b = 2;\nfim(a);\na = 3;";
        let variables = [variable("a", "1"), variable("b", "7"), variable("z", "0")];
        let values = inline_values(source, 3, &variables);
        assert_eq!(values, [(3, "a: 1".to_owned()), (1, "b: 7".to_owned())]);
    }
}
