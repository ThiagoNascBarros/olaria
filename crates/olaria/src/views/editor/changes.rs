//! What changed since the staged version, in the margin of the code (OLARIA-058): a green bar for
//! new lines, blue for changed ones and a red mark where lines were removed. They follow the text
//! being typed. A click opens the change between the lines, to stage it or to undo it.

use std::{sync::Arc, time::Duration};

use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        diff::{Diff, DiffFile, DiffHunkSeparator, DiffState},
        h_flex,
        input::{EditorState, GutterDecoration, GutterDecorationCollection},
        v_flex,
    },
    div,
};
use olaria_core::{
    editing::line_changes::{ChangeKind, LineChange, changed_lines},
    vcs::git::Repository,
};

use super::{DocumentEvent, DocumentPanel, document::line_bytes};
use crate::{
    actions::{ClosePeek, NextChange, PreviousChange},
    assets::AppIcon,
    theme::{editor_background, editor_colors},
};

/// Typing waits this long before the lines are compared again.
const COMPARE_DELAY: Duration = Duration::from_millis(300);
/// Lines of a change that show at once; the rest scrolls.
const MAX_ROWS: usize = 14;

pub(super) struct Changes {
    marks: GutterDecorationCollection,
    /// The staged version, with the line endings of the editor. `None` when Git does not have it.
    index: Option<Arc<str>>,
    lines: Vec<LineChange>,
    pub(super) peek: Option<ChangePeek>,
    loading: Task<()>,
    comparing: Task<()>,
}

/// The change open between the lines.
pub(super) struct ChangePeek {
    pub(super) view: Entity<ChangeView>,
    change: LineChange,
    pub(super) rows: usize,
    _events: Subscription,
}

impl ChangePeek {
    /// The line it is below, starting at 0.
    pub(super) fn line(&self) -> usize {
        self.change.end.saturating_sub(1)
    }
}

impl Changes {
    pub(super) fn new(editor: &Entity<EditorState>, cx: &mut gpui_kit::App) -> Self {
        let marks = editor
            .update(cx, |editor, cx| editor.create_gutter_decorations_collection(Vec::new(), cx));
        Self {
            marks,
            index: None,
            lines: Vec::new(),
            peek: None,
            loading: Task::ready(()),
            comparing: Task::ready(()),
        }
    }
}

fn read_index(path: &std::path::Path) -> Option<String> {
    let repository = Repository::find(path.parent()?).ok()??;
    repository.index_text(path).ok()?.map(|text| text.replace("\r\n", "\n"))
}

/// Whether the mark of the change is next to this line.
fn is_at(change: &LineChange, line: usize) -> bool {
    match change.kind {
        // Between two lines, so on either of them.
        ChangeKind::Deleted => line == change.start || line + 1 == change.start,
        _ => (change.start..change.end).contains(&line),
    }
}

/// These lines of a text, with their endings.
fn lines_of(text: &str, (start, end): (usize, usize)) -> Vec<&str> {
    text.split_inclusive('\n').skip(start).take(end - start).collect()
}

/// The change alone, in patch format.
fn patch_of(name: &str, old: &str, new: &str, change: &LineChange) -> String {
    let removed = lines_of(old, change.old);
    let added = lines_of(new, (change.start, change.end));
    let place = |start: usize, count: usize| if count == 0 { start } else { start + 1 };
    let mut patch = format!(
        "--- a/{name}\n+++ b/{name}\n@@ -{},{} +{},{} @@\n",
        place(change.old.0, removed.len()),
        removed.len(),
        place(change.start, added.len()),
        added.len(),
    );
    let signed = removed.iter().map(|line| ('-', line)).chain(added.iter().map(|line| ('+', line)));
    for (sign, line) in signed {
        patch.push(sign);
        patch.push_str(line);
        if !line.ends_with('\n') {
            patch.push_str("\n\\ No newline at end of file\n");
        }
    }
    patch
}

impl DocumentPanel {
    /// Lines that differ from the staged version, starting at 0.
    pub fn changes(&self) -> &[LineChange] {
        &self.changes.lines
    }

    pub fn change_view(&self) -> Option<&Entity<ChangeView>> {
        self.changes.peek.as_ref().map(|peek| &peek.view)
    }

    /// Reads the staged version again, after something was staged or committed.
    pub fn load_index(&mut self, cx: &mut Context<Self>) {
        let path = self.document().path().to_path_buf();
        self.changes.loading = cx.spawn(async move |this, cx| {
            let index = cx.background_spawn(async move { read_index(&path) }).await;
            this.update(cx, |this, cx| {
                this.changes.index = index.map(Arc::from);
                this.compare_with_index(Duration::ZERO, cx);
            })
            .ok();
        });
    }

    pub(super) fn schedule_changes(&mut self, cx: &mut Context<Self>) {
        self.compare_with_index(COMPARE_DELAY, cx);
    }

    fn compare_with_index(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let Some(index) = self.changes.index.clone() else {
            self.changes.comparing = Task::ready(());
            return self.set_changes(Vec::new(), cx);
        };
        self.changes.comparing = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let Ok(text) = this.read_with(cx, |this, cx| this.text(cx)) else { return };
            let changes = cx.background_spawn(async move { changed_lines(&index, &text) }).await;
            this.update(cx, |this, cx| this.set_changes(changes, cx)).ok();
        });
    }

    fn set_changes(&mut self, changes: Vec<LineChange>, cx: &mut Context<Self>) {
        if self.changes.lines == changes {
            return;
        }
        let colors = editor_colors(cx).changes;
        let text = self.editor.read(cx).text().clone();
        let marks = changes.iter().map(|change| {
            let color = match change.kind {
                ChangeKind::Added => colors.added,
                ChangeKind::Modified => colors.modified,
                ChangeKind::Deleted => colors.deleted,
            };
            GutterDecoration::new(line_bytes(&text, change.start, change.end)).with_color(color)
        });
        let marks = marks.collect();
        self.changes.marks.set(marks, cx);
        self.changes.lines = changes;
        // The open one closes when it was staged or undone, and follows its lines otherwise.
        if let Some(open) = self.changes.peek.as_ref().map(|peek| peek.change)
            && !self.changes.lines.contains(&open)
        {
            self.changes.peek = None;
            self.make_room(cx);
        }
        cx.notify();
    }

    /// A click in the margin next to this line. `false` when there is no change there.
    pub(super) fn click_change(
        &mut self,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(index) = self.changes.lines.iter().position(|change| is_at(change, line)) else {
            return false;
        };
        let is_open = |peek: &ChangePeek| peek.change == self.changes.lines[index];
        match self.changes.peek.as_ref().is_some_and(is_open) {
            true => self.close_change(window, cx),
            false => self.open_change(index, window, cx),
        }
        true
    }

    /// `Alt+F5` and `Shift+Alt+F5`: the cursor goes to the change after or before it, and so does
    /// the open one.
    pub fn step_change(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.changes.lines.len();
        if count == 0 {
            return;
        }
        let line = self.cursor(cx).0 as usize - 1;
        let open = self.changes.peek.as_ref().map(|peek| peek.change);
        let at = |change: &LineChange| match open {
            Some(open) => (change.start, change.old.0).cmp(&(open.start, open.old.0)),
            None => change.start.cmp(&line),
        };
        let index = match next {
            true => self.changes.lines.iter().position(|change| at(change).is_gt()).unwrap_or(0),
            false => self.changes.lines.iter().rposition(|it| at(it).is_lt()).unwrap_or(count - 1),
        };
        let line = self.changes.lines[index].start.min(self.line_count(cx) as usize - 1);
        self.go_to((line as u32, 0), window, cx);
        if open.is_some() {
            self.open_change(index, window, cx);
        }
    }

    /// Shows a change below its lines, in place of what was open there.
    fn open_change(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(change) = self.changes.lines.get(index).copied() else { return };
        let Some(old) = self.changes.index.clone() else { return };
        self.close_peek(window, cx);
        self.close_breakpoint_settings(window, cx);
        let patch = patch_of(&self.name(), &old, &self.text(cx), &change);
        let lines = change.old.1 - change.old.0 + change.end - change.start;
        let place = format!("Alteração {} de {}", index + 1, self.changes.lines.len());
        let view = cx.new(|cx| ChangeView::new(place, &patch, cx));
        let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            ChangeEvent::Close => this.close_change(window, cx),
            ChangeEvent::Step(next) => this.step_change(*next, window, cx),
            ChangeEvent::Stage => {
                if let Some(peek) = &this.changes.peek {
                    // Git counts from 1.
                    let lines = peek.change.start + 1..peek.change.end + 1;
                    cx.emit(DocumentEvent::StageLines(lines));
                }
            }
            ChangeEvent::Undo => this.undo_change(window, cx),
        });
        // One row for the bar and a bit for the borders and the scrollbar.
        let rows = lines.min(MAX_ROWS) + 3;
        view.focus_handle(cx).focus(window, cx);
        self.changes.peek = Some(ChangePeek { view, change, rows, _events: events });
        self.make_room(cx);
        cx.notify();
        cx.defer_in(window, |this, _, cx| this.reveal_change(cx));
    }

    /// Scrolls just enough for the open change to show whole.
    fn reveal_change(&mut self, cx: &mut Context<Self>) {
        let Some((line, rows)) = self.changes.peek.as_ref().map(|peek| (peek.line(), peek.rows))
        else {
            return;
        };
        self.editor.update(cx, |editor, cx| {
            let Some(height) = editor.line_height() else { return };
            let map = editor.display_map();
            let below = map.buffer_line_to_display_row(line)
                + map.visible_wrap_row_count_for_buffer_line(line)
                + rows;
            let mut offset = editor.scroll_offset();
            let hidden = height * below as f32 + offset.y - editor.input_bounds().size.height;
            if hidden > gpui_kit::px(0.) {
                offset.y -= hidden;
                editor.set_scroll_offset(offset, cx);
            }
        });
    }

    pub fn close_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.changes.peek.take().is_some() {
            self.focus(window, cx);
            self.make_room(cx);
            cx.notify();
        }
    }

    /// The staged lines come back to the text, with `Ctrl+Z` to go back.
    fn undo_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.changes.peek.as_ref().map(|peek| peek.change) else { return };
        let Some(index) = self.changes.index.clone() else { return };
        let text = self.text(cx);
        // Something may have been typed since the last comparison.
        if !changed_lines(&index, &text).contains(&open) {
            return self.compare_with_index(Duration::ZERO, cx);
        }
        let start: usize = lines_of(&text, (0, open.start)).iter().map(|line| line.len()).sum();
        let changed = lines_of(&text, (open.start, open.end));
        let end = start + changed.iter().map(|line| line.len()).sum::<usize>();
        let old = lines_of(&index, open.old).concat();
        self.close_change(window, cx);
        self.apply_edits(vec![(start..end, old)], window, cx);
        self.compare_with_index(Duration::ZERO, cx);
    }

    pub(super) fn on_change_actions(&self, root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &NextChange, window, cx| {
            this.step_change(true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &PreviousChange, window, cx| {
            this.step_change(false, window, cx);
        }))
    }
}

pub(super) enum ChangeEvent {
    Close,
    Step(bool),
    Stage,
    Undo,
}

/// One change with its commands, drawn between the lines.
pub struct ChangeView {
    /// "Alteração 2 de 3".
    place: SharedString,
    diff: Entity<DiffState>,
    focus_handle: FocusHandle,
}

impl EventEmitter<ChangeEvent> for ChangeView {}

impl ChangeView {
    fn new(place: String, patch: &str, cx: &mut Context<Self>) -> Self {
        let files = DiffFile::parse(patch).unwrap_or_default();
        let diff = cx.new(|cx| DiffState::new(files, cx).with_context_lines(None));
        Self { place: place.into(), diff, focus_handle: cx.focus_handle() }
    }

    pub fn place(&self) -> &SharedString {
        &self.place
    }
}

impl Focusable for ChangeView {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ChangeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tool = |id: &'static str, icon, label: &'static str, hint: &'static str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(hint)
                .accessibility_label(label)
        };
        let bar = h_flex()
            .flex_none()
            .px_2()
            .py_0p5()
            .gap_1()
            .bg(cx.theme().muted)
            .child(
                div()
                    .id("change-place")
                    .aria_label(self.place.clone())
                    .font_semibold()
                    .child(self.place.clone())
                    .test_support(),
            )
            .child(
                tool("previous", AppIcon::ArrowUp, "Alteração anterior", "Anterior (Shift+Alt+F5)")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChangeEvent::Step(false)))),
            )
            .child(
                tool("next", AppIcon::ArrowDown, "Próxima alteração", "Próxima (Alt+F5)")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChangeEvent::Step(true)))),
            )
            .child(div().flex_1())
            .child(
                Button::new("stage")
                    .outline()
                    .xsmall()
                    .icon(Icon::new(AppIcon::Add))
                    .label("Preparar alteração")
                    .tooltip("Salva o arquivo e prepara só este trecho")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChangeEvent::Stage))),
            )
            .child(
                Button::new("undo")
                    .outline()
                    .xsmall()
                    .icon(Icon::new(AppIcon::Undo))
                    .label("Desfazer alteração")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChangeEvent::Undo))),
            )
            .child(
                tool("close", AppIcon::Dismiss, "Fechar a alteração", "Fechar (Esc)")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ChangeEvent::Close))),
            );
        let diff = Diff::new(&self.diff)
            .header_visible(false)
            .hunk_separator(DiffHunkSeparator::Simple)
            .size_full();
        v_flex()
            .id("change")
            .key_context("Peek")
            .track_focus(&self.focus_handle)
            .size_full()
            .occlude()
            .bg(editor_background(cx))
            .border_y_1()
            .border_color(cx.theme().primary)
            .on_action(cx.listener(|_, _: &ClosePeek, _, cx| cx.emit(ChangeEvent::Close)))
            .child(bar)
            .child(div().flex_1().min_h_0().child(diff))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_alone_is_a_patch() {
        let (old, new) = ("a\nb\nc\nd", "a\nB\nc\nd\ne");
        let changes = changed_lines(old, new);
        let patch = patch_of("x.cs", old, new, &changes[0]);
        assert_eq!(patch, "--- a/x.cs\n+++ b/x.cs\n@@ -2,1 +2,1 @@\n-b\n+B\n");
        let patch = patch_of("x.cs", old, new, &changes[1]);
        assert!(patch.contains("-d\n\\ No newline at end of file\n+d\n+e\n\\ No newline"));
        for change in &changes {
            let files = DiffFile::parse(&patch_of("x.cs", old, new, change)).unwrap();
            assert_eq!(files.len(), 1);
        }
    }

    #[test]
    fn a_removal_is_on_the_lines_around_it() {
        let change = changed_lines("a\nb\nc\n", "a\nc\n")[0];
        assert!(is_at(&change, 0) && is_at(&change, 1) && !is_at(&change, 2));
    }
}
