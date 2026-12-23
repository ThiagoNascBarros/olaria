//! Code snippets in a tab (OLARIA-036): `Tab` after a shortcut, "Inserir trecho" (`Ctrl+K,
//! Ctrl+X`), "Envolver com" (`Ctrl+K, Ctrl+S`), the fields that `Tab` goes through and the
//! clipboard history (`Ctrl+Shift+V`).

use std::ops::Range;

use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Pixels, Point, Subscription, Window, anchored,
    component::{
        ActiveTheme as _,
        input::{
            self, InputEditsEvent, RangeDecoration, RangeDecorationCollection,
            RangeDecorationStyle, RopeExt as _,
        },
    },
    deferred, div, point, px,
};
use lsp_types::{Range as LspRange, TextEdit};
use olaria_core::editing::{
    clipboard_ring::preview,
    document::LineEnding,
    snippets::{self, Session, Snippet},
};

use super::DocumentPanel;
use crate::{
    actions::{
        CutLines, CutSelectionOrLine, ExpandSnippet, FinishSnippet, InsertSnippet, LeaveSnippet,
        NextSnippetField, PasteFromClipboardRing, PreviousSnippetField, SurroundWith,
    },
    assets::AppIcon,
    integrations::snippets::Snippets,
    theme::accents,
    views::editor::snippet_list::{ListItem, SnippetList, SnippetListEvent},
};

/// The fields of the snippet being filled.
pub(super) struct SnippetState {
    session: Session,
    fields: RangeDecorationCollection,
    current: RangeDecorationCollection,
    /// The insertion itself, which the editor reports like any edit: `(start, old end, new end)`.
    own_edit: Option<(usize, usize, usize)>,
    _edits: Subscription,
}

/// What the list next to the cursor is for.
enum Purpose {
    Insert(Vec<Snippet>),
    Surround(Vec<Snippet>),
    Ring,
}

pub(super) struct SnippetPopup {
    view: Entity<SnippetList>,
    purpose: Purpose,
    at: Point<Pixels>,
    _subscription: Subscription,
}

impl DocumentPanel {
    /// The snippets' name for the tab's language, when it has snippets.
    fn snippet_language(&self) -> Option<&'static str> {
        (super::language_of(&self.document) == "csharp").then_some("csharp")
    }

    /// While a snippet is being filled, `Tab`, `Shift+Tab`, `Enter` and `Esc` go through it.
    pub(super) fn snippet_key_context(&self) -> &'static str {
        if self.snippet.is_some() { "Snippet" } else { "Document" }
    }

    pub(super) fn on_snippet_actions(&self, element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(|this, _: &ExpandSnippet, window, cx| {
                if !this.expand_shortcut(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &NextSnippetField, _, cx| this.step_field(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousSnippetField, _, cx| {
                this.step_field(false, cx);
            }))
            .on_action(cx.listener(|this, _: &FinishSnippet, _, cx| this.finish_snippet(true, cx)))
            .on_action(cx.listener(|this, _: &LeaveSnippet, _, cx| this.finish_snippet(false, cx)))
            .on_action(cx.listener(|this, _: &InsertSnippet, window, cx| {
                this.open_snippet_list(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SurroundWith, window, cx| {
                this.open_snippet_list(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PasteFromClipboardRing, window, cx| {
                this.open_clipboard_ring(window, cx);
            }))
            // The editor writes the clipboard; the ring reads it right after.
            .capture_action(|_: &input::Copy, _, cx| Snippets::remember_clipboard(cx))
            .capture_action(|_: &input::Cut, _, cx| Snippets::remember_clipboard(cx))
            .capture_action(|_: &CutSelectionOrLine, _, cx| Snippets::remember_clipboard(cx))
            .capture_action(|_: &CutLines, _, cx| Snippets::remember_clipboard(cx))
    }

    /// `Tab` right after a snippet's shortcut, with no selection, expands it.
    fn expand_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(language) = self.snippet_language() else { return false };
        let selections = self.editor.read(cx).selections();
        let [(cursor, _)] = selections.as_slice() else { return false };
        if !cursor.is_empty() {
            return false;
        }
        let text = self.text(cx);
        let end = cursor.end;
        let start = word_start(&text, end);
        let Some(store) = Snippets::get(cx) else { return false };
        let Some(snippet) = store.catalog().by_shortcut(language, &text[start..end]).cloned()
        else {
            return false;
        };
        self.insert_snippet(&snippet, start..end, None, window, cx);
        true
    }

    /// Replaces `range` with the snippet, adds the `using` lines it needs and starts filling its
    /// fields.
    fn insert_snippet(
        &mut self,
        snippet: &Snippet,
        range: Range<usize>,
        selected: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_snippet(false, cx);
        let source = self.text(cx).to_string();
        let line_start = source[..range.start].rfind('\n').map_or(0, |at| at + 1);
        let indent: String =
            source[line_start..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let (width, use_tabs) = self.indent(cx);
        let line_ending = match self.document().line_ending() {
            LineEnding::CrLf => "\r\n",
            LineEnding::Lf => "\n",
        };
        let context = snippets::Context {
            indent,
            indent_unit: if use_tabs { "\t".into() } else { " ".repeat(width) },
            line_ending: line_ending.into(),
            selected,
            class_name: snippets::class_name(&source, range.start),
        };
        let expansion = snippets::expand(snippet, &context);
        let usings = snippets::missing_usings(&source, &snippet.imports, line_ending)
            .filter(|(at, _)| *at <= range.start);
        let shift = usings.as_ref().map_or(0, |(_, text)| text.len());
        let at = range.start + shift;
        // One edit, so `Ctrl+Z` undoes the snippet and its `using` lines together.
        let (start, new_text) = match usings {
            Some((position, text)) => {
                (position, format!("{text}{}{}", &source[position..range.start], expansion.text))
            }
            None => (range.start, expansion.text.clone()),
        };
        let own_edit = (start, range.end, start + new_text.len());
        self.editor.update(cx, |editor, cx| {
            let rope = editor.text();
            let range =
                LspRange::new(rope.offset_to_position(start), rope.offset_to_position(range.end));
            editor.apply_lsp_edits(&vec![TextEdit { range, new_text }], window, cx);
        });
        let Some(session) = Session::start(&expansion, at) else {
            let end = expansion.end + at;
            self.editor.update(cx, |editor, cx| editor.set_selections(vec![(end..end, false)], cx));
            return;
        };
        let (fields, current) = self.editor.update(cx, |editor, cx| {
            (
                editor.create_range_decorations_collection(Vec::new(), cx),
                editor.create_range_decorations_collection(Vec::new(), cx),
            )
        });
        self.snippet = Some(SnippetState {
            session,
            fields,
            current,
            own_edit: Some(own_edit),
            _edits: cx.subscribe(&self.editor, |this, _, event: &InputEditsEvent, cx| {
                this.follow_snippet_edits(event, cx);
            }),
        });
        self.select_field(cx);
        cx.notify();
    }

    /// Selects every copy of the current field, so typing replaces them all, and draws the fields.
    fn select_field(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &self.snippet else { return };
        let color = accents(cx).blue;
        let fill = cx.theme().accent;
        let fields = state
            .session
            .all()
            .map(|range| {
                RangeDecoration::new(range.clone())
                    .with_style(RangeDecorationStyle::Fill)
                    .with_color(fill)
            })
            .collect();
        state.fields.set(fields, cx);
        let current: Vec<_> = state.session.current().to_vec();
        let frames = current
            .iter()
            .map(|range| {
                RangeDecoration::new(range.clone())
                    .with_style(RangeDecorationStyle::Frame)
                    .with_color(color)
            })
            .collect();
        state.current.set(frames, cx);
        let selections = current.into_iter().map(|range| (range, false)).collect();
        self.editor.update(cx, |editor, cx| editor.set_selections(selections, cx));
    }

    fn step_field(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(state) = &mut self.snippet else { return };
        match forward {
            true => state.session.next(),
            false => state.session.previous(),
        }
        self.select_field(cx);
    }

    /// `Enter` takes the cursor to `$end$`; `Esc` leaves it where it is.
    pub(super) fn finish_snippet(&mut self, to_end: bool, cx: &mut Context<Self>) {
        let Some(state) = self.snippet.take() else { return };
        state.fields.dispose(cx);
        state.current.dispose(cx);
        let end = state.session.end();
        self.editor.update(cx, |editor, cx| {
            if to_end {
                editor.set_selections(vec![(end..end, false)], cx);
            } else if let Some((cursor, _)) = editor.selections().first().cloned() {
                editor.set_selections(vec![(cursor.end..cursor.end, false)], cx);
            }
        });
        cx.notify();
    }

    /// Typing inside a field keeps it; an edit anywhere else ends the snippet.
    fn follow_snippet_edits(&mut self, event: &InputEditsEvent, cx: &mut Context<Self>) {
        let Some(state) = &mut self.snippet else { return };
        let mut inside = true;
        for (edit, _) in event.edits() {
            let edit = (edit.start_byte, edit.old_end_byte, edit.new_end_byte);
            if state.own_edit == Some(edit) {
                state.own_edit = None;
                continue;
            }
            inside &= state.session.follow_edit(edit.0, edit.1, edit.2);
        }
        if !inside {
            if let Some(state) = self.snippet.take() {
                state.fields.dispose(cx);
                state.current.dispose(cx);
            }
            cx.notify();
            return;
        }
        let Some(state) = &self.snippet else { return };
        let fill = cx.theme().accent;
        let color = accents(cx).blue;
        let all = state.session.all().map(|range| {
            RangeDecoration::new(range.clone())
                .with_style(RangeDecorationStyle::Fill)
                .with_color(fill)
        });
        state.fields.set(all.collect(), cx);
        let current = state.session.current().iter().map(|range| {
            RangeDecoration::new(range.clone())
                .with_style(RangeDecorationStyle::Frame)
                .with_color(color)
        });
        state.current.set(current.collect(), cx);
    }

    /// The cursor's place in the window, for the list next to it.
    fn caret_point(&self, cx: &Context<Self>) -> Point<Pixels> {
        let editor = self.editor.read(cx);
        match editor.prepaint_caret_geometry() {
            Some(caret) => {
                let bounds = caret.cursor_bounds();
                point(bounds.origin.x, bounds.origin.y + caret.line_height())
            }
            None => editor.input_bounds().origin + point(px(48.), px(24.)),
        }
    }

    /// "Inserir trecho", or "Envolver com" around the selection.
    fn open_snippet_list(&mut self, surround: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(language) = self.snippet_language() else { return };
        let Some(store) = Snippets::get(cx) else { return };
        let snippets: Vec<Snippet> = match surround {
            true => store.catalog().surrounding(language),
            false => store.catalog().for_language(language),
        }
        .into_iter()
        .cloned()
        .collect();
        let items = snippets
            .iter()
            .map(|snippet| ListItem {
                label: snippet.title.clone().into(),
                detail: snippet.shortcut.clone().unwrap_or_default().into(),
                note: snippet.description.clone().into(),
            })
            .collect();
        let (title, purpose) = match surround {
            true => ("Envolver com:", Purpose::Surround(snippets)),
            false => ("Inserir trecho:", Purpose::Insert(snippets)),
        };
        self.show_popup(title, AppIcon::Snippet, items, false, purpose, window, cx);
    }

    fn open_clipboard_ring(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = Snippets::get(cx) else { return };
        let items = store
            .ring()
            .items()
            .map(|text| {
                let first = text.lines().find(|line| !line.trim().is_empty()).unwrap_or(text);
                let lines = text.lines().count().max(1);
                ListItem {
                    label: first.trim().to_owned().into(),
                    detail: match lines {
                        1 => "1 linha".into(),
                        lines => format!("{lines} linhas").into(),
                    },
                    // One line is already the label.
                    note: if lines > 1 { preview(text, 3).into() } else { "".into() },
                }
            })
            .collect();
        let title = "Histórico da área de transferência:";
        self.show_popup(title, AppIcon::ClipboardRing, items, true, Purpose::Ring, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn show_popup(
        &mut self,
        title: &'static str,
        icon: AppIcon,
        items: Vec<ListItem>,
        code: bool,
        purpose: Purpose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.caret_point(cx);
        let view = cx.new(|cx| SnippetList::new(title, icon, items, code, window, cx));
        let subscription = cx.subscribe_in(&view, window, |this, _, event, window, cx| {
            this.on_popup_event(*event, window, cx);
        });
        self.snippet_popup = Some(SnippetPopup { view, purpose, at, _subscription: subscription });
        cx.notify();
    }

    pub(super) fn close_snippet_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.snippet_popup.take().is_some() {
            self.editor.update(cx, |editor, cx| editor.focus(window, cx));
            cx.notify();
        }
    }

    fn on_popup_event(
        &mut self,
        event: SnippetListEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(popup) = self.snippet_popup.take() else { return };
        self.editor.update(cx, |editor, cx| editor.focus(window, cx));
        cx.notify();
        let SnippetListEvent::Pick(index) = event else { return };
        match popup.purpose {
            Purpose::Insert(snippets) => {
                let Some(snippet) = snippets.get(index) else { return };
                let cursor =
                    self.editor.read(cx).selections().first().map(|(range, _)| range.clone());
                let range = cursor.unwrap_or_default();
                self.insert_snippet(snippet, range, None, window, cx);
            }
            Purpose::Surround(snippets) => {
                let Some(snippet) = snippets.get(index) else { return };
                let (range, selected) = self.surrounded_lines(cx);
                self.insert_snippet(snippet, range, Some(selected), window, cx);
            }
            Purpose::Ring => {
                if Snippets::take_from_ring(index, cx).is_some() {
                    window.dispatch_action(Box::new(input::Paste), cx);
                }
            }
        }
    }

    /// The selected lines, whole, for "Envolver com": the range to replace starts after the
    /// indentation of the first line, which the snippet keeps.
    fn surrounded_lines(&self, cx: &Context<Self>) -> (Range<usize>, String) {
        let text = self.text(cx);
        let selection = self.editor.read(cx).selections().first().map(|(range, _)| range.clone());
        let selection = selection.unwrap_or_default();
        if selection.is_empty() {
            return (selection, String::new());
        }
        let start = text[..selection.start].rfind('\n').map_or(0, |at| at + 1);
        // A selection that ends at the start of a line does not take that line.
        let last = match selection.end > start && text[..selection.end].ends_with('\n') {
            true => selection.end - 1,
            false => selection.end,
        };
        let end = text[last..].find('\n').map_or(text.len(), |at| last + at);
        let end = if text[..end].ends_with('\r') { end - 1 } else { end };
        let indent = text[start..].len() - text[start..].trim_start_matches([' ', '\t']).len();
        (start + indent..end, text[start..end].to_owned())
    }

    /// The list next to the cursor, over the code.
    pub(super) fn render_snippet_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let popup = self.snippet_popup.as_ref()?;
        let list = div()
            .occlude()
            .on_mouse_down_out(
                cx.listener(|this, _, window, cx| this.close_snippet_popup(window, cx)),
            )
            .child(popup.view.clone());
        let element =
            deferred(anchored().position(popup.at).snap_to_window_with_margin(px(8.)).child(list))
                .with_priority(2);
        Some(element.into_any_element())
    }
}

/// Where the word before `offset` starts, for a shortcut.
fn word_start(text: &str, offset: usize) -> usize {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '~' || c == '#';
    offset
        - text[..offset]
            .chars()
            .rev()
            .take_while(|c| is_word(*c))
            .map(char::len_utf8)
            .sum::<usize>()
}
