//! Edit › Advanced in a code tab: line commands, comments and cursors at other occurrences.
//!
//! The work is done by pure functions in `olaria-core`; here the plan is applied as one undo step.

use gpui_kit::{
    ClipboardItem, Context, Div, InteractiveElement as _, Window,
    component::input::{self, RopeExt as _},
};
use lsp_types::{Range as LspRange, TextEdit};
use olaria_core::editing::{
    comments::{self, CommentStyle},
    line_ops::{self, EditPlan, Indent, Sel},
    matches,
};

use super::document::DocumentPanel;
use crate::actions::{
    CommentSelection, CutLines, CutSelectionOrLine, DeleteLines, DuplicateSelection,
    InsertCaretsAtAllMatching, InsertNextMatchingCaret, JoinLines, MakeLowercase, MakeUppercase,
    MoveLinesDown, MoveLinesUp, OpenLineAbove, OpenLineBelow, PasteSelectionOrLines,
    RemoveLastSecondaryCaret, SkipMatchingCaret, ToggleBlockComment, ToggleLineComment,
    UncommentSelection,
};

/// What multi-cursor commands remember between presses.
#[derive(Debug, Default)]
pub struct CursorMemory {
    /// Selections in the order they were added by `Shift+Alt+.`, valid while the editor keeps
    /// the same ones.
    order: Vec<Sel>,
    /// The occurrences are whole words: the first press started from a cursor.
    whole_word: bool,
    /// Text that `Ctrl+L` or `Ctrl+X` without a selection put on the clipboard: pasting it again
    /// inserts whole lines above the cursor.
    cut_lines: Option<String>,
}

impl DocumentPanel {
    /// Selections in the editor, as `olaria-core` takes them.
    pub fn selections(&self, cx: &gpui_kit::App) -> Vec<Sel> {
        let selections = self.editor().read(cx).selections();
        selections
            .into_iter()
            .map(|(range, reversed)| match reversed {
                true => Sel::new(range.end, range.start),
                false => Sel::new(range.start, range.end),
            })
            .collect()
    }

    fn set_selections(&self, sels: &[Sel], cx: &mut Context<Self>) {
        let ranges = sels.iter().map(|sel| (sel.range(), sel.head < sel.anchor)).collect();
        self.editor().update(cx, |editor, cx| editor.set_selections(ranges, cx));
    }

    /// Applies the edits as one replacement, so `Ctrl+Z` undoes the whole command, then places the
    /// cursors.
    pub fn apply_plan(&mut self, plan: EditPlan, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx).to_string();
        if let Some((range, new_text)) = plan.as_single_edit(&text) {
            self.editor().update(cx, |editor, cx| {
                let rope = editor.text();
                let range = LspRange::new(
                    rope.offset_to_position(range.start),
                    rope.offset_to_position(range.end),
                );
                editor.apply_lsp_edits(&vec![TextEdit { range, new_text }], window, cx);
            });
            self.after_edit(cx);
        }
        if !plan.selections.is_empty() {
            self.set_selections(&plan.selections, cx);
        }
    }

    fn run(
        &mut self,
        command: impl FnOnce(&str, &[Sel]) -> EditPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.text(cx).to_string();
        let plan = command(&text, &self.selections(cx));
        self.apply_plan(plan, window, cx);
    }

    fn comment_style(&self) -> Option<CommentStyle> {
        CommentStyle::for_path(self.document().path())
    }

    fn comment_with(
        &mut self,
        command: impl FnOnce(&str, &[Sel], &CommentStyle) -> EditPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(style) = self.comment_style() {
            self.run(|text, sels| command(text, sels, &style), window, cx);
        }
    }

    fn cut_lines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx).to_string();
        let (plan, clipboard) = line_ops::cut_lines(&text, &self.selections(cx));
        cx.write_to_clipboard(ClipboardItem::new_string(clipboard.clone()));
        self.cursor_memory.cut_lines = Some(clipboard);
        self.apply_plan(plan, window, cx);
    }

    fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selections(cx).iter().all(Sel::is_empty) {
            true => self.cut_lines(window, cx),
            false => {
                self.cursor_memory.cut_lines = None;
                window.dispatch_action(Box::new(input::Cut), cx);
            }
        }
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
        let sels = self.selections(cx);
        match (&self.cursor_memory.cut_lines, clipboard) {
            (Some(lines), Some(clipboard))
                if *lines == clipboard && sels.iter().all(Sel::is_empty) =>
            {
                let lines = lines.clone();
                self.run(|text, sels| line_ops::paste_lines(text, sels, &lines), window, cx);
            }
            _ => window.dispatch_action(Box::new(input::Paste), cx),
        }
    }

    /// The selections in the order they were added, when the editor still has the remembered ones.
    fn ordered_selections(&mut self, cx: &gpui_kit::App) -> Vec<Sel> {
        let current = self.selections(cx);
        let memory = &mut self.cursor_memory;
        let sorted = |sels: &[Sel]| {
            let mut ranges: Vec<_> = sels.iter().map(Sel::range).collect();
            ranges.sort_by_key(|range| range.start);
            ranges
        };
        if sorted(&memory.order) == sorted(&current) {
            return memory.order.clone();
        }
        // Started by hand: from a cursor, occurrences are whole words; from a selection, its text.
        memory.whole_word = current.last().is_some_and(Sel::is_empty);
        current
    }

    fn remember_order(&mut self, sels: Vec<Sel>, cx: &mut Context<Self>) {
        // The active selection comes first in the editor; the order stays here.
        self.set_selections(&sels, cx);
        self.cursor_memory.order = sels;
    }

    fn insert_next_match(&mut self, skip: bool, cx: &mut Context<Self>) {
        let order = self.ordered_selections(cx);
        let text = self.text(cx).to_string();
        let whole_word = self.cursor_memory.whole_word;
        let next = match skip {
            true => matches::skip_match(&text, &order, whole_word),
            false => matches::next_match(&text, &order, whole_word),
        };
        let Some(next) = next else { return };
        let Some(added) = next.last().copied() else { return };
        let selects_word = !skip && next.len() == order.len();
        match next.len() == 1 || selects_word {
            true => self.set_selections(&next, cx),
            false => {
                // `add_selection` scrolls to the new occurrence.
                self.set_selections(&next[..next.len() - 1], cx);
                let range = added.range();
                self.editor().update(cx, |editor, cx| editor.add_selection(range, cx));
            }
        }
        self.cursor_memory.order = next;
    }

    fn insert_all_matches(&mut self, cx: &mut Context<Self>) {
        let order = self.ordered_selections(cx);
        let text = self.text(cx).to_string();
        let all = matches::all_matches(&text, &order, self.cursor_memory.whole_word);
        if !all.is_empty() {
            self.remember_order(all, cx);
        }
    }

    fn remove_last_caret(&mut self, cx: &mut Context<Self>) {
        let mut order = self.ordered_selections(cx);
        if order.len() > 1 {
            order.pop();
            self.remember_order(order, cx);
        }
    }

    fn indent_style(&self, cx: &gpui_kit::App) -> Indent {
        let (width, use_tabs) = self.indent(cx);
        Indent { use_tabs, width }
    }

    /// Handlers of Edit › Advanced, for the element around the editor.
    pub fn on_advanced_actions(&self, element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(|this, _: &DuplicateSelection, window, cx| {
                this.run(line_ops::duplicate, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveLinesUp, window, cx| {
                this.run(|text, sels| line_ops::move_lines(text, sels, true), window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveLinesDown, window, cx| {
                this.run(|text, sels| line_ops::move_lines(text, sels, false), window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteLines, window, cx| {
                this.run(line_ops::delete_lines, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CutLines, window, cx| this.cut_lines(window, cx)))
            .on_action(cx.listener(|this, _: &CutSelectionOrLine, window, cx| this.cut(window, cx)))
            .on_action(
                cx.listener(|this, _: &PasteSelectionOrLines, window, cx| this.paste(window, cx)),
            )
            .on_action(cx.listener(|this, _: &OpenLineAbove, window, cx| {
                let indent = this.indent_style(cx);
                this.run(|text, sels| line_ops::open_line(text, sels, true, &indent), window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenLineBelow, window, cx| {
                let indent = this.indent_style(cx);
                this.run(|text, sels| line_ops::open_line(text, sels, false, &indent), window, cx);
            }))
            .on_action(cx.listener(|this, _: &MakeUppercase, window, cx| {
                this.run(|text, sels| line_ops::change_case(text, sels, true), window, cx);
            }))
            .on_action(cx.listener(|this, _: &MakeLowercase, window, cx| {
                this.run(|text, sels| line_ops::change_case(text, sels, false), window, cx);
            }))
            .on_action(cx.listener(|this, _: &JoinLines, window, cx| {
                this.run(line_ops::join_lines, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CommentSelection, window, cx| {
                this.comment_with(
                    |text, sels, style| comments::comment(text, sels, style, true),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &UncommentSelection, window, cx| {
                this.comment_with(
                    |text, sels, style| comments::comment(text, sels, style, false),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &ToggleLineComment, window, cx| {
                this.comment_with(comments::toggle_line_comment, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleBlockComment, window, cx| {
                this.comment_with(comments::toggle_block_comment, window, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertNextMatchingCaret, _, cx| {
                this.insert_next_match(false, cx);
            }))
            .on_action(cx.listener(|this, _: &SkipMatchingCaret, _, cx| {
                this.insert_next_match(true, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertCaretsAtAllMatching, _, cx| {
                this.insert_all_matches(cx);
            }))
            .on_action(cx.listener(|this, _: &RemoveLastSecondaryCaret, _, cx| {
                this.remove_last_caret(cx);
            }))
    }
}
