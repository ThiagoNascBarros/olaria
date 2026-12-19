//! The quick find bar of a tab: highlights, marks on the scrollbar, navigation and replacing.

use std::{ops::Range, time::Duration};

use gpui_kit::{
    AppContext as _, Context, Entity, Subscription, Task, Window,
    component::{
        ActiveTheme as _,
        input::{
            InputEditsEvent, OverviewRulerDecoration, OverviewRulerDecorationCollection,
            OverviewRulerLane, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle,
        },
    },
};
use olaria_core::editing::{matcher::Matcher, search::SearchQuery};

use super::{DocumentEvent, DocumentPanel};
use crate::views::editor::{QuickFind, QuickFindEvent, QuickScope, QuickStatus};

/// Typing in the editor waits this long before the matches are counted again.
const REFRESH_DELAY: Duration = Duration::from_millis(100);

pub(super) struct QuickBar {
    pub(super) view: Entity<QuickFind>,
    pub(super) open: bool,
    matches: Vec<Range<usize>>,
    current: Option<usize>,
    /// Where the search started, so typing finds the next match from there.
    anchor: usize,
    /// The area of the "Selection" scope, kept in step with edits.
    area: Vec<Range<usize>>,
    highlights: RangeDecorationCollection,
    current_mark: RangeDecorationCollection,
    area_marks: RangeDecorationCollection,
    ruler: OverviewRulerDecorationCollection,
    refresh: Task<()>,
    _subscriptions: [Subscription; 2],
}

/// Where a search in other files continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindElsewhere {
    pub query: SearchQuery,
    pub scope: QuickScope,
    pub forward: bool,
}

impl DocumentPanel {
    pub fn quick_find(&self) -> Option<&Entity<QuickFind>> {
        self.quick.as_ref().filter(|bar| bar.open).map(|bar| &bar.view)
    }

    /// Matches highlighted by the quick bar, for tests and the status of other files.
    pub fn quick_matches(&self) -> &[Range<usize>] {
        self.quick.as_ref().filter(|bar| bar.open).map_or(&[], |bar| &bar.matches)
    }

    /// Ctrl+F and Ctrl+H: the selection, or the word at the cursor, becomes the search. A selection
    /// of several lines starts the "Selection" scope instead.
    pub fn open_quick_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let bar = self.ensure_quick(window, cx);
        let editor = self.editor.read(cx);
        let selected = editor.selected_text().to_string();
        let selections: Vec<_> = editor.selections().into_iter().map(|(range, _)| range).collect();
        let many_lines = selected.contains('\n');
        let text = match selected.is_empty() {
            true => Some(self.word_at_cursor(cx)),
            false => (!many_lines).then_some(selected),
        };
        let anchor = editor.selected_range().start;
        let current_scope = bar.read(cx).scope();
        let scope = match (many_lines, current_scope) {
            (true, _) => QuickScope::Selection,
            (false, QuickScope::Selection) => QuickScope::Document,
            (false, scope) => scope,
        };
        if let Some(quick) = &mut self.quick {
            quick.open = true;
            quick.anchor = anchor;
            quick.area = if many_lines { selections } else { Vec::new() };
        }
        bar.update(cx, |bar, cx| bar.start(replace, text, scope, window, cx));
        self.refresh_quick(true, cx);
        cx.notify();
    }

    pub fn close_quick_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(quick) = &mut self.quick else { return };
        quick.open = false;
        quick.area.clear();
        quick.matches.clear();
        for collection in [&quick.highlights, &quick.current_mark, &quick.area_marks] {
            collection.clear(cx);
        }
        quick.ruler.clear(cx);
        self.editor.update(cx, |editor, cx| editor.focus(window, cx));
        cx.notify();
    }

    fn ensure_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<QuickFind> {
        if let Some(quick) = &self.quick {
            return quick.view.clone();
        }
        let view = cx.new(|cx| QuickFind::new(window, cx));
        let (highlights, current_mark, area_marks, ruler) = self.editor.update(cx, |editor, cx| {
            (
                editor.create_range_decorations_collection(Vec::new(), cx),
                editor.create_range_decorations_collection(Vec::new(), cx),
                editor.create_range_decorations_collection(Vec::new(), cx),
                editor.create_overview_ruler_decorations_collection(Vec::new(), cx),
            )
        });
        let subscriptions = [
            cx.subscribe_in(&view, window, |this, _, event: &QuickFindEvent, window, cx| {
                this.on_quick_event(event, window, cx);
            }),
            cx.subscribe(&self.editor, |this, _, event: &InputEditsEvent, cx| {
                this.follow_edits(event, cx);
            }),
        ];
        self.quick = Some(QuickBar {
            view: view.clone(),
            open: false,
            matches: Vec::new(),
            current: None,
            anchor: 0,
            area: Vec::new(),
            highlights,
            current_mark,
            area_marks,
            ruler,
            refresh: Task::ready(()),
            _subscriptions: subscriptions,
        });
        view
    }

    fn on_quick_event(
        &mut self,
        event: &QuickFindEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            QuickFindEvent::Changed => {
                if let Some(quick) = &self.quick {
                    quick.view.update(cx, |view, cx| view.set_status(QuickStatus::Empty, cx));
                }
                self.refresh_quick(true, cx);
            }
            QuickFindEvent::Next => self.find_next(true, window, cx),
            QuickFindEvent::Previous => self.find_next(false, window, cx),
            QuickFindEvent::ReplaceNext => self.replace_next(window, cx),
            QuickFindEvent::ReplaceAll => self.replace_all(window, cx),
            QuickFindEvent::Close => self.close_quick_find(window, cx),
        }
    }

    /// Moves the "Selection" area along with the edits, as the editor moves its decorations.
    fn follow_edits(&mut self, event: &InputEditsEvent, cx: &mut Context<Self>) {
        let Some(quick) = &mut self.quick else { return };
        if !quick.open {
            return;
        }
        for (edit, _) in event.edits() {
            for area in &mut quick.area {
                let shift = |at: usize| match at {
                    at if at <= edit.start_byte => at,
                    at if at >= edit.old_end_byte => at + edit.new_end_byte - edit.old_end_byte,
                    _ => edit.new_end_byte,
                };
                *area = shift(area.start)..shift(area.end).max(shift(area.start));
            }
        }
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REFRESH_DELAY).await;
            this.update(cx, |this, cx| this.refresh_quick(false, cx)).ok();
        });
        if let Some(quick) = &mut self.quick {
            quick.refresh = task;
        }
    }

    fn compile(&self, cx: &Context<Self>) -> Option<Result<Matcher, String>> {
        let quick = self.quick.as_ref()?;
        let query = quick.view.read(cx).query(cx);
        if query.text.is_empty() {
            return None;
        }
        Some(Matcher::compile(&query).map_err(|error| error.to_string()))
    }

    /// Counts and highlights the matches again. With `jump`, selects the first one after where the
    /// search started, as Visual Studio does while the user types.
    fn refresh_quick(&mut self, jump: bool, cx: &mut Context<Self>) {
        let compiled = self.compile(cx);
        let text = self.text(cx).to_string();
        let colors = (cx.theme().primary.opacity(0.28), cx.theme().info.opacity(0.10));
        let ruler_color = cx.theme().primary;
        let Some(quick) = &mut self.quick else { return };
        if !quick.open {
            return;
        }
        let status = match compiled {
            None => {
                quick.matches.clear();
                QuickStatus::Empty
            }
            Some(Err(message)) => {
                quick.matches.clear();
                QuickStatus::Error(message.into())
            }
            Some(Ok(matcher)) => {
                let area = quick.area.clone();
                let selected = quick.view.read(cx).scope() == QuickScope::Selection;
                quick.matches = matcher
                    .find_all(&text)
                    .into_iter()
                    .filter(|found| {
                        !selected
                            || area.iter().any(|a| a.start <= found.start && found.end <= a.end)
                    })
                    .collect();
                match (quick.matches.len(), quick.view.read(cx).status()) {
                    // "Replace all" said how many it replaced; none left is no news.
                    (0, QuickStatus::Replaced(count)) => QuickStatus::Replaced(*count),
                    (total, _) => QuickStatus::Count { current: 0, total },
                }
            }
        };
        let fill = |range: &Range<usize>, color| {
            RangeDecoration::new(range.clone())
                .with_style(RangeDecorationStyle::Fill)
                .with_color(color)
        };
        quick.highlights.set(quick.matches.iter().map(|range| fill(range, colors.0)).collect(), cx);
        let area_marks = quick.area.iter().map(|range| fill(range, colors.1)).collect();
        quick.area_marks.set(area_marks, cx);
        let marks = quick.matches.iter().map(|range| {
            OverviewRulerDecoration::new(range.clone())
                .with_lane(OverviewRulerLane::Center)
                .with_color(ruler_color)
        });
        quick.ruler.set(marks.collect(), cx);
        quick.view.update(cx, |view, cx| view.set_status(status, cx));
        if jump {
            let anchor = quick.anchor;
            if let Some(index) = quick.matches.iter().position(|range| range.end > anchor) {
                self.select_match(index, cx);
                return;
            }
            if !quick.matches.is_empty() {
                self.select_match(0, cx);
                return;
            }
        }
        self.sync_current(cx);
    }

    /// The current match is the one the selection covers.
    fn sync_current(&mut self, cx: &mut Context<Self>) {
        let selected = self.editor.read(cx).selected_range();
        let current_color = cx.theme().primary.opacity(0.6);
        let Some(quick) = &mut self.quick else { return };
        quick.current = quick.matches.iter().position(|range| *range == selected);
        let mark = quick.current.map(|index| {
            RangeDecoration::new(quick.matches[index].clone())
                .with_style(RangeDecorationStyle::Fill)
                .with_color(current_color)
        });
        quick.current_mark.set(mark.into_iter().collect(), cx);
        let status = match quick.view.read(cx).status() {
            QuickStatus::Count { total, .. } => QuickStatus::Count {
                current: quick.current.map_or(0, |index| index + 1),
                total: *total,
            },
            other => other.clone(),
        };
        quick.view.update(cx, |view, cx| view.set_status(status, cx));
    }

    fn select_match(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(range) = self.quick.as_ref().and_then(|quick| quick.matches.get(index).cloned())
        else {
            return;
        };
        self.editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
        self.sync_current(cx);
    }

    /// F3 and Shift+F3. Past the last match of the document, a search in many files goes on in
    /// the next file.
    pub fn find_next(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(quick) = &self.quick else {
            // Nothing searched yet: F3 starts a search, as in Visual Studio.
            self.open_quick_find(false, window, cx);
            return;
        };
        if !quick.open {
            quick.view.clone().update(cx, |view, cx| view.remember_find(cx));
            if let Some(quick) = &mut self.quick {
                quick.open = true;
            }
            self.refresh_quick(false, cx);
        }
        let Some(quick) = &self.quick else { return };
        let scope = quick.view.read(cx).scope();
        let selected = self.editor.read(cx).selected_range();
        let count = quick.matches.len();
        let next = match forward {
            true => quick
                .matches
                .iter()
                .position(|range| range.start >= selected.end && *range != selected),
            false => quick
                .matches
                .iter()
                .rposition(|range| range.end <= selected.start && *range != selected),
        };
        let next = match (next, scope.is_many_files()) {
            (Some(index), _) => Some(index),
            (None, true) => {
                let query = quick.view.read(cx).query(cx);
                cx.emit(DocumentEvent::FindElsewhere(FindElsewhere { query, scope, forward }));
                return;
            }
            // Wraps around the document.
            (None, false) if count > 0 => Some(if forward { 0 } else { count - 1 }),
            (None, false) => None,
        };
        if let Some(index) = next {
            self.select_match(index, cx);
        }
    }

    /// Selects the first (or last) match, after opening the file from another one's search.
    pub fn continue_search(
        &mut self,
        query: &SearchQuery,
        scope: QuickScope,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bar = self.ensure_quick(window, cx);
        bar.update(cx, |bar, cx| bar.continue_with(query, scope, window, cx));
        if let Some(quick) = &mut self.quick {
            quick.open = true;
            quick.anchor = 0;
        }
        self.refresh_quick(false, cx);
        let count = self.quick.as_ref().map_or(0, |quick| quick.matches.len());
        if count > 0 {
            self.select_match(if forward { 0 } else { count - 1 }, cx);
        }
    }

    fn replace_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(matcher)) = self.compile(cx) else { return };
        let Some(quick) = &self.quick else { return };
        let replacement = quick.view.read(cx).replacement(cx);
        let current = quick.current.and_then(|index| quick.matches.get(index).cloned());
        let Some(current) = current else {
            // As in Visual Studio, the first press only goes to the match.
            self.find_next(true, window, cx);
            return;
        };
        let text = self.text(cx).to_string();
        let edit = matcher
            .replacements(&text, &replacement)
            .into_iter()
            .find(|(range, _)| *range == current);
        let Some((range, after)) = edit else { return };
        let end = range.start + after.len();
        self.apply_edits(vec![(range, after)], window, cx);
        if let Some(quick) = &mut self.quick {
            quick.anchor = end;
        }
        self.editor.update(cx, |editor, cx| editor.set_selected_range(end..end, cx));
        self.refresh_quick(true, cx);
    }

    /// Replaces every match in one edit, so one undo brings them all back.
    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(quick) = &self.quick else { return };
        let view = quick.view.read(cx);
        let (scope, query, replacement) = (view.scope(), view.query(cx), view.replacement(cx));
        if scope.is_many_files() {
            cx.emit(DocumentEvent::ReplaceInFiles { query, replacement, scope });
            return;
        }
        let Some(Ok(matcher)) = self.compile(cx) else { return };
        let matches = quick.matches.clone();
        let text = self.text(cx).to_string();
        let edits: Vec<_> = matcher
            .replacements(&text, &replacement)
            .into_iter()
            .filter(|(range, _)| matches.contains(range))
            .collect();
        let (Some(first), Some(last)) = (edits.first(), edits.last()) else { return };
        let span = first.0.start..last.0.end;
        let shifted: Vec<_> = edits
            .iter()
            .map(|(range, after)| (range.start - span.start..range.end - span.start, after.clone()))
            .collect();
        let replaced = olaria_core::editing::replace::apply_edits(&text[span.clone()], &shifted);
        let count = edits.len();
        self.apply_edits(vec![(span, replaced)], window, cx);
        self.refresh_quick(false, cx);
        if let Some(quick) = &self.quick {
            quick.view.update(cx, |view, cx| view.set_status(QuickStatus::Replaced(count), cx));
        }
    }
}
