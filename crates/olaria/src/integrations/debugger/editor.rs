//! Editor integration: gutter marks, inline values and hover.

use std::{ops::Range, path::PathBuf, rc::Rc, time::Duration};

use gpui_kit::{
    App, Task, WeakEntity, Window,
    assets::IconNamed as _,
    component::ActiveTheme as _,
    component::input::{
        HoverProvider, InlayHintProvider, LineDecoration, LineDecorationProvider, Rope,
        RopeExt as _,
    },
};
use lsp_types::{Hover, InlayHint, InlayHintLabel};

use olaria_core::debug::{
    breakpoint::{Breakpoint, Glyph},
    eval::Variable,
};

use super::{Debugger, Stopped};
use crate::{assets::AppIcon, theme::accents, views::editor::DocumentPanel};

/// Pause before a DataTip, besides the one of the editor.
const TIP_DELAY: Duration = Duration::from_millis(250);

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
                let (icon, color) = match debugger.is_unbound(point) {
                    true => (AppIcon::Warning, cx.theme().warning),
                    false => (breakpoint_icon(point), colors.breakpoint),
                };
                let mark = LineDecoration::new(point.line).with_gutter_icon(icon.path(), color);
                match point.enabled {
                    true => mark.with_background(colors.breakpoint.opacity(0.10)),
                    false => mark,
                }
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

/// The drawing of a breakpoint, the same in the gutter and in the window.
pub fn breakpoint_icon(point: &Breakpoint) -> AppIcon {
    match point.glyph() {
        Glyph::Plain => AppIcon::Breakpoint,
        Glyph::Conditional => AppIcon::BreakpointConditional,
        Glyph::Tracepoint => AppIcon::Tracepoint,
        Glyph::Disabled => AppIcon::BreakpointDisabled,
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
        let Some(debugger) = self.debugger.upgrade() else { return fallback };
        let Some(path) = document_path(&self.panel, cx) else { return fallback };
        if debugger.read(cx).stopped().is_none() {
            return fallback;
        }
        if debugger.read(cx).tip_covers(&path, offset) {
            return Task::ready(Ok(None));
        }
        let (debugger, panel, source) =
            (self.debugger.clone(), self.panel.clone(), text.to_string());
        cx.spawn(async move |cx| {
            // Moving the mouse gives up on this one.
            cx.background_executor().timer(TIP_DELAY).await;
            let selection = panel.read_with(cx, |panel, cx| {
                let editor = panel.editor().read(cx);
                (editor.selected_range(), editor.selected_text().to_string())
            });
            let Some((range, expression)) = hovered_expression(&source, offset, selection.ok())
            else {
                return fallback.await;
            };
            let evaluating = debugger.update(cx, |debugger, _| {
                debugger.evaluate(&expression, "hover").map(|value| (value, debugger.generation()))
            });
            let Ok(Some((evaluating, generation))) = evaluating else { return fallback.await };
            let Ok(variable) = evaluating.await else { return fallback.await };
            debugger
                .update(cx, |debugger, cx| {
                    if debugger.generation() == generation {
                        debugger.show_tip(path, range, variable, cx);
                    }
                })
                .ok();
            // The balloon is the debugger's own, with a tree and buttons.
            Ok(None)
        })
    }
}

/// What the mouse asks about: the selection, if it is under it, or the name with its path. Calls
/// are left out, because they could change the program.
fn hovered_expression(
    source: &str,
    offset: usize,
    selection: Option<(Range<usize>, String)>,
) -> Option<(Range<usize>, String)> {
    if let Some((range, text)) = selection
        && range.contains(&offset)
        && !text.trim().is_empty()
        && !text.contains(['(', '\n', '=', ';'])
    {
        return Some((range, text.trim().to_owned()));
    }
    let start = source[..offset].rfind('\n').map_or(0, |end| end + 1);
    let line = source[start..].split('\n').next().unwrap_or_default();
    let (range, expression) = expression_at(line, offset - start)?;
    Some((start + range.start..start + range.end, expression.to_owned()))
}

/// The expression at the cursor of a tab, for "Inspeção Rápida".
pub fn expression_at_cursor(panel: &DocumentPanel, cx: &App) -> Option<String> {
    let editor = panel.editor().read(cx);
    let selected = editor.selected_text().to_string();
    if !selected.trim().is_empty() {
        return (!selected.contains('\n')).then(|| selected.trim().to_owned());
    }
    let source = editor.text().to_string();
    hovered_expression(&source, editor.selected_range().start, None).map(|(_, text)| text)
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
    fn hovering_takes_the_selection_but_never_a_call() {
        let source = "x;\nvar n = a.B + c;";
        let at = |text: &str| source.find(text).unwrap();
        let start = at("a.B");
        let sum = Some((start..start + 7, "a.B + c".to_owned()));
        assert_eq!(hovered_expression(source, start + 1, sum.clone()).unwrap().1, "a.B + c");
        assert_eq!(hovered_expression(source, at("n ="), sum).unwrap().1, "n");
        let call = Some((start..start + 3, "f()".to_owned()));
        assert_eq!(
            hovered_expression(source, start + 2, call).unwrap(),
            (start..start + 3, "a.B".to_owned())
        );
    }

    #[test]
    fn values_go_to_the_closest_mention_above() {
        let variable = |name: &str, value: &str| Variable {
            name: name.into(),
            value: value.into(),
            kind: String::new(),
            ..Variable::default()
        };
        let source = "int a = 1;\nint b = a;\nx.b = 2;\nfim(a);\na = 3;";
        let variables = [variable("a", "1"), variable("b", "7"), variable("z", "0")];
        let values = inline_values(source, 3, &variables);
        assert_eq!(values, [(3, "a: 1".to_owned()), (1, "b: 7".to_owned())]);
    }
}
