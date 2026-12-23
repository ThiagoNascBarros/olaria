//! Navigate backward and forward (`Alt+←` / `Alt+→`, the toolbar and the mouse's side buttons).

use std::path::Path;

use gpui_kit::{App, Context, Entity, SharedString, Window};
use olaria_core::navigation::{History, Place};

use super::Workspace;
use crate::views::editor::DocumentPanel;

/// Places shown in the list of each toolbar button.
const LISTED: usize = 15;

#[derive(Default)]
pub(super) struct Navigation {
    pub history: History,
    /// Where the cursor was last seen, to tell a long jump from typing.
    last: Option<Place>,
}

impl Navigation {
    pub fn remap(&mut self, from: &Path, to: &Path) {
        self.history.remap(from, to);
        if let Some(last) = &mut self.last
            && let Some(path) = olaria_core::files::remap(&last.path, from, to)
        {
            last.path = path;
        }
    }
}

/// The cursor of a tab as a place, starting at 0.
pub(super) fn place_of(panel: &Entity<DocumentPanel>, cx: &App) -> Place {
    let panel = panel.read(cx);
    let (line, column) = panel.cursor(cx);
    Place::new(panel.document().path(), line - 1, column - 1)
}

impl Workspace {
    /// Where the cursor of the active tab is.
    pub(super) fn current_place(&self, cx: &App) -> Option<Place> {
        let active = self.editor()?.read(cx).active()?.clone();
        Some(place_of(&active, cx))
    }

    pub(super) fn on_cursor_moved(
        &mut self,
        panel: &Entity<DocumentPanel>,
        cx: &mut Context<Self>,
    ) {
        // The arrows of "Ir para Tudo" show files without navigating; its Enter records.
        if self.go_to_all.is_some() {
            return;
        }
        let place = place_of(panel, cx);
        let navigation = &mut self.navigation;
        if navigation.last.as_ref().is_none_or(|last| last.path != place.path) {
            navigation.history.visit(&place.path);
        }
        if let Some(last) = navigation.last.take()
            && History::is_navigation(&last, &place)
        {
            navigation.history.record(last);
            self.sync_navigation(cx);
        }
        self.navigation.last = Some(place);
    }

    /// Records a navigation that is about to happen, from where the cursor is now to `to`.
    pub(super) fn record_navigation(
        &mut self,
        from: Option<Place>,
        to: Place,
        cx: &mut Context<Self>,
    ) {
        if let Some(from) = from
            && History::is_navigation(&from, &to)
        {
            self.navigation.history.record(from);
        }
        self.navigation.history.visit(&to.path);
        self.navigation.last = Some(to);
        self.sync_navigation(cx);
    }

    /// Goes back (negative) or forward `steps` places.
    pub(super) fn navigate(&mut self, steps: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let Some(current) = self.current_place(cx).or_else(|| self.navigation.last.clone()) else {
            return;
        };
        let history = &mut self.navigation.history;
        let count = steps.unsigned_abs() as usize;
        let target = match steps < 0 {
            true => history.back_by(count, current),
            false => history.forward_by(count, current),
        };
        let Some(target) = target else { return };
        // A file deleted since: skip it, as Visual Studio does.
        if !target.path.exists() {
            self.navigation.history.forget(&target.path);
            self.navigation.last = None;
            self.sync_navigation(cx);
            return self.navigate(steps.signum(), window, cx);
        }
        self.navigation.last = Some(target.clone());
        self.sync_navigation(cx);
        self.open_file(&editor, target.path, Some((target.line, target.column)), window, cx);
    }

    /// Updates the lists of the toolbar's buttons.
    pub(super) fn sync_navigation(&self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let history = &self.navigation.history;
        let labels = |places: &mut dyn Iterator<Item = &Place>| -> Vec<SharedString> {
            places.map(|place| place.label().into()).collect()
        };
        let back = labels(&mut history.back_places(LISTED));
        let forward = labels(&mut history.forward_places(LISTED));
        editor.update(cx, |editor, cx| editor.set_navigation(back, forward, cx));
    }
}
