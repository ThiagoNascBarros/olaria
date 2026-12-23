//! What the data editors (OLARIA-039) keep in the tab: the bar above the text and the
//! formatting buttons of Markdown.

use gpui_kit::{
    AnyEntity, AnyView, Context, Div, InteractiveElement as _, Window,
    component::input::RopeExt as _,
};
use lsp_types::{Range as LspRange, TextEdit};
use olaria_core::language::data::{
    DataKind,
    markdown::{self, Format},
};

use super::{DocumentEvent, DocumentPanel};
use crate::actions::{MarkdownBold, MarkdownItalic, ShowMarkdownPreview};

pub(super) struct DataParts {
    header: Option<AnyView>,
    /// Keeps the checking alive while the tab is open.
    _support: AnyEntity,
}

impl DocumentPanel {
    /// The bar shown above the text (schema or Markdown buttons) and what feeds it.
    pub fn set_header(
        &mut self,
        header: Option<AnyView>,
        support: AnyEntity,
        cx: &mut Context<Self>,
    ) {
        self.data = Some(DataParts { header, _support: support });
        cx.notify();
    }

    pub(super) fn data_header(&self) -> Option<AnyView> {
        self.data.as_ref().and_then(|data| data.header.clone())
    }

    /// The support of the data editor, for tests and the preview.
    pub fn data_support(&self) -> Option<&AnyEntity> {
        self.data.as_ref().map(|data| &data._support)
    }

    /// A formatting button of Markdown, on each selection.
    pub fn format_markdown(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        let mut ranges: Vec<_> =
            self.editor.read(cx).selections().into_iter().map(|(range, _)| range).collect();
        ranges.sort_by_key(|range| range.start);
        let source = self.editor.read(cx).text().to_string();
        let mut selections = Vec::new();
        let mut shift = 0isize;
        let mut edits = Vec::new();
        for range in &ranges {
            let (text, inner) = markdown::apply(format, &source[range.clone()]);
            let start = range.start as isize + shift;
            selections.push(((start as usize + inner.start)..(start as usize + inner.end), false));
            shift += text.len() as isize - range.len() as isize;
            edits.push((range.clone(), text));
        }
        self.editor.update(cx, |editor, cx| {
            // From the last, so the earlier ranges stay where they are.
            for (range, new_text) in edits.into_iter().rev() {
                let rope = editor.text();
                let range = LspRange::new(
                    rope.offset_to_position(range.start),
                    rope.offset_to_position(range.end),
                );
                editor.apply_lsp_edits(&vec![TextEdit { range, new_text }], window, cx);
            }
            editor.set_selections(selections, cx);
        });
        self.editor.update(cx, |editor, cx| editor.focus(window, cx));
    }

    pub fn is_markdown(&self) -> bool {
        DataKind::of(self.document.path()) == Some(DataKind::Markdown)
    }

    /// Ctrl+K, V and the formatting shortcuts, only in Markdown.
    pub(super) fn on_data_actions(&self, element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(
                |this, _: &ShowMarkdownPreview, _, cx| match this.is_markdown() {
                    true => cx.emit(DocumentEvent::MarkdownPreview),
                    false => cx.propagate(),
                },
            ))
            .on_action(cx.listener(|this, _: &MarkdownBold, window, cx| match this.is_markdown() {
                true => this.format_markdown(Format::Bold, window, cx),
                false => cx.propagate(),
            }))
            .on_action(cx.listener(
                |this, _: &MarkdownItalic, window, cx| match this.is_markdown() {
                    true => this.format_markdown(Format::Italic, window, cx),
                    false => cx.propagate(),
                },
            ))
    }
}
