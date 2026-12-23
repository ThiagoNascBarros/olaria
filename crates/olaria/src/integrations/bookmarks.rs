//! Bookmarks of the solution (OLARIA-037): the marks in the gutter and on the scrollbar of each
//! tab, and following the edits of their files.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    App, Context, Entity, WeakEntity,
    assets::IconNamed as _,
    component::{
        ActiveTheme as _,
        input::{InputEvent, LineDecoration, LineDecorationProvider},
    },
};
use olaria_core::editing::bookmarks::{Bookmarks, Direction};

use crate::{
    assets::AppIcon, integrations::debugger::Debugger, theme::editor_colors,
    views::editor::DocumentPanel,
};

/// The bookmarks, shared by the tabs, the Bookmarks window and the session.
#[derive(Default)]
pub struct BookmarkStore {
    bookmarks: Bookmarks,
}

impl BookmarkStore {
    pub fn bookmarks(&self) -> &Bookmarks {
        &self.bookmarks
    }

    pub fn set(&mut self, bookmarks: Bookmarks, cx: &mut Context<Self>) {
        self.bookmarks = bookmarks;
        cx.notify();
    }

    /// Changes the bookmarks and tells everyone who shows them.
    pub fn change<R>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Bookmarks) -> R,
    ) -> R {
        let result = change(&mut self.bookmarks);
        cx.notify();
        result
    }

    pub fn toggle(&mut self, path: &Path, line: u32, text: &str, cx: &mut Context<Self>) {
        self.change(cx, |bookmarks| bookmarks.toggle(path, line, text));
    }

    /// Where "Próximo"/"Anterior" go from the cursor.
    pub fn step(
        &self,
        path: &Path,
        line: u32,
        direction: Direction,
        in_folder: bool,
    ) -> Option<(PathBuf, u32)> {
        let found = self.bookmarks.step(path, line, direction, in_folder)?;
        Some((found.path.clone(), found.line))
    }

    pub fn remap_paths(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        if self.bookmarks.remap_paths(from, to) {
            cx.notify();
        }
    }

    pub fn forget_under(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.bookmarks.forget_under(path) {
            cx.notify();
        }
    }

    /// Starts showing the bookmarks of a tab and following its edits.
    pub fn attach(
        &mut self,
        panel: &Entity<DocumentPanel>,
        debugger: &Entity<Debugger>,
        cx: &mut Context<Self>,
    ) {
        let path = panel.read(cx).document().path().to_path_buf();
        let editor = panel.read(cx).editor().clone();
        let text = editor.read(cx).text().to_string();
        // The file may have changed outside since the bookmarks were saved.
        if self.bookmarks.relocate(&path, &text) {
            cx.notify();
        }
        let store = cx.weak_entity();
        let weak_panel = panel.downgrade();
        editor.update(cx, |editor, cx| {
            let marks = Marks { store, panel: weak_panel.clone(), debugger: debugger.downgrade() };
            editor.create_line_decorations_collection(Rc::new(marks), cx);
        });
        let mut previous = text;
        cx.subscribe(&editor, move |this, editor, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let Some(panel) = weak_panel.upgrade() else { return };
            let path = panel.read(cx).document().path().to_path_buf();
            if this.bookmarks.lines_in(&path).is_empty() {
                previous = editor.read(cx).text().to_string();
                return;
            }
            let text = editor.read(cx).text().to_string();
            if text.split('\n').count() != previous.split('\n').count() {
                this.bookmarks.follow_edit(&path, &previous, &text);
            }
            this.bookmarks.update_hashes(&path, &text);
            previous = text;
            cx.notify();
        })
        .detach();
        let store = cx.entity();
        editor.update(cx, |_, cx| {
            cx.observe(&store, |editor, _, cx| editor.refresh(cx)).detach();
        });
        let lines = |store: &Self, path: &Path| -> Vec<usize> {
            let lines = store.bookmarks.lines_in(path).into_iter();
            lines.filter(|(_, enabled)| *enabled).map(|(line, _)| line as usize).collect()
        };
        let now = lines(self, &path);
        panel.update(cx, |panel, cx| {
            panel.set_bookmark_lines(now, cx);
            cx.observe(&store, move |panel, store, cx| {
                let path = panel.document().path().to_path_buf();
                let found = lines(store.read(cx), &path);
                panel.set_bookmark_lines(found, cx);
            })
            .detach();
        });
    }
}

/// The bookmark icons in the gutter. A breakpoint on the same line keeps its own icon: the
/// bookmark still shows on the scrollbar and in the Bookmarks window.
struct Marks {
    store: WeakEntity<BookmarkStore>,
    panel: WeakEntity<DocumentPanel>,
    debugger: WeakEntity<Debugger>,
}

impl LineDecorationProvider for Marks {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let (Some(store), Some(panel)) = (self.store.upgrade(), self.panel.upgrade()) else {
            return Vec::new();
        };
        let path = panel.read(cx).document().path();
        let debugger = self.debugger.upgrade();
        let has_breakpoint = |line: usize| {
            debugger.as_ref().is_some_and(|debugger| {
                let points = debugger.read(cx).breakpoints();
                points.iter().any(|point| point.line == line && point.path == path)
            })
        };
        let color = editor_colors(cx).overview.bookmark;
        let muted = cx.theme().muted_foreground;
        store
            .read(cx)
            .bookmarks
            .lines_in(path)
            .into_iter()
            .map(|(line, enabled)| (line as usize, enabled))
            .filter(|(line, _)| rows.contains(line) && !has_breakpoint(*line))
            .map(|(line, enabled)| {
                let (icon, color) = match enabled {
                    true => (AppIcon::BookmarkFilled, color),
                    false => (AppIcon::Bookmark, muted),
                };
                LineDecoration::new(line).with_gutter_icon(icon.path(), color)
            })
            .collect()
    }

    fn has_gutter_icons(&self) -> bool {
        true
    }
}
