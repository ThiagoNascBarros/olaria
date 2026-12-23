//! The comparison of two points of the history, and undoing a reset (OLARIA-062).

use std::time::Duration;

use gpui_kit::{
    AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{DockPlacement, panel_handle},
        h_flex,
    },
    div,
};
use olaria_core::vcs::git::{Range, ResetMode};

use super::{EditorEvent, EditorView, GitEvent};
use crate::{assets::AppIcon, views::git_repository::ComparePanel};

/// How long a reset can be undone from the status bar.
const UNDO_TIME: Duration = Duration::from_secs(30);

/// A reset that has just happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetUndo {
    pub branch: String,
    /// Where it went.
    pub commit: String,
    pub mode: ResetMode,
}

impl EditorView {
    pub fn range(&self) -> Option<&gpui_kit::Entity<ComparePanel>> {
        self.range.as_ref().map(|(panel, _)| panel)
    }

    /// Shows a comparison in its tab, which is always the same one.
    pub fn show_range(&mut self, range: Range, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = &self.git_source else { return };
        let repository = source.repository.clone();
        let panel = match self.range().cloned() {
            Some(panel) => {
                panel.update(cx, |panel, cx| panel.show(repository, range, cx));
                panel
            }
            None => {
                let panel = cx.new(|cx| ComparePanel::new(repository, range, cx));
                let subscription = cx.subscribe(&panel, |_, _, event: &GitEvent, cx| {
                    cx.emit(EditorEvent::Git(event.clone()));
                });
                self.range = Some((panel.clone(), subscription));
                self.dock.update(cx, |dock, cx| {
                    let handle = panel_handle(panel.clone());
                    dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
                });
                panel
            }
        };
        self.show_panel(&panel, DockPlacement::Center, window, cx);
    }

    pub(super) fn refresh_range(&mut self, cx: &mut Context<Self>) {
        if let (Some(panel), Some(source)) = (self.range().cloned(), &self.git_source) {
            let repository = source.repository.clone();
            panel.update(cx, |panel, cx| panel.refresh(repository, cx));
        }
    }

    pub fn close_range(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((panel, _)) = self.range.take() {
            self.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
    }

    /// Offers to undo a reset for a while.
    pub fn set_reset_undo(&mut self, undo: Option<ResetUndo>, cx: &mut Context<Self>) {
        self.reset_undo = undo.map(|undo| {
            let leaving = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(UNDO_TIME).await;
                this.update(cx, |this, cx| this.set_reset_undo(None, cx)).ok();
            });
            (undo, std::rc::Rc::new(leaving))
        });
        cx.notify();
    }

    pub(super) fn render_reset_undo(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (undo, _) = self.reset_undo.clone()?;
        let commit = undo.commit.get(..7).unwrap_or(&undo.commit);
        let note = format!("{} voltou para {commit}.", undo.branch);
        let note = div().id("reset-note").aria_label(note.clone()).child(note).test_support();
        let button = Button::new("undo-reset")
            .ghost()
            .xsmall()
            .icon(Icon::new(AppIcon::Undo).xsmall())
            .label("Desfazer redefinição")
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(EditorEvent::Git(GitEvent::UndoReset(undo.clone())));
            }));
        Some(h_flex().gap_1().child(note).child(button).into_any_element())
    }
}
