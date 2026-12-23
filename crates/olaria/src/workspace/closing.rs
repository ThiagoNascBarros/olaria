//! Closing tabs, the solution and the window.

use gpui_kit::{
    AsyncWindowContext, Context, Entity, WeakEntity, Window, component::WindowExt as _,
};

use super::{Screen, Unsaved, Workspace};
use crate::{
    dialogs::{Choice, Tone, ask},
    views::editor::DocumentPanel,
};

impl Workspace {
    /// Asks about unsaved changes. `true` if it is safe to close everything.
    pub(super) async fn confirm_unsaved(
        this: &WeakEntity<Self>,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        Self::wait_for_saves(this, cx).await;
        if !Self::confirm_merges(this, cx).await {
            return false;
        }
        match this.read_with(cx, |this, cx| this.dirty(cx)) {
            Ok(dirty) => Self::confirm_discard(this, dirty, cx).await,
            Err(_) => true,
        }
    }

    /// Waits for the save in progress. Until it ends, what is left to save is unknown.
    pub(super) async fn wait_for_saves(this: &WeakEntity<Self>, cx: &mut AsyncWindowContext) {
        if let Ok(lock) = this.read_with(cx, |this, _| this.save_lock.clone()) {
            lock.lock().await;
        }
    }

    pub(super) async fn confirm_discard(
        this: &WeakEntity<Self>,
        dirty: Vec<Entity<DocumentPanel>>,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        Self::auto_save_before_closing(this, &dirty, cx).await;
        let mut dirty = dirty;
        dirty.retain(|panel| panel.read_with(cx, |panel, _| panel.is_dirty()));
        let message = match &dirty[..] {
            [] => return true,
            [panel] => {
                let name = panel.read_with(cx, |panel, _| panel.name());
                format!("{name} tem alterações que ainda não foram salvas.")
            }
            many => format!("{} arquivos têm alterações que ainda não foram salvas.", many.len()),
        };
        let answer = ask(
            "Salvar as alterações?",
            message,
            vec![
                Choice::new("Cancelar", Tone::Neutral, None),
                Choice::new("Não salvar", Tone::Danger, Some(Unsaved::Discard)),
                Choice::new("Salvar", Tone::Primary, Some(Unsaved::Save)),
            ],
            cx,
        );
        match answer.await.flatten() {
            None => false,
            Some(Unsaved::Discard) => true,
            Some(Unsaved::Save) => {
                for panel in &dirty {
                    if !Self::save_document(this, panel, cx).await {
                        return false;
                    }
                }
                true
            }
        }
    }

    pub(super) fn close_document(
        &mut self,
        panel: Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            Self::wait_for_saves(&this, cx).await;
            let dirty = panel.read_with(cx, |panel, _| panel.is_dirty());
            let dirty = if dirty { vec![panel.clone()] } else { Vec::new() };
            if Self::confirm_discard(&this, dirty, cx).await {
                this.update_in(cx, |this, window, cx| {
                    if let Some(editor) = this.editor().cloned() {
                        editor.update(cx, |editor, cx| editor.remove_document(&panel, window, cx));
                        if editor.read(cx).documents().next().is_none() {
                            this.focus_handle.focus(window, cx);
                        }
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    /// "Fechar todos…": asks once about the ones with changes, then closes all of them.
    pub(super) fn close_documents(
        &mut self,
        panels: Vec<Entity<DocumentPanel>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            Self::wait_for_saves(&this, cx).await;
            let dirty: Vec<_> = panels
                .iter()
                .filter(|panel| panel.read_with(cx, |panel, _| panel.is_dirty()))
                .cloned()
                .collect();
            if Self::confirm_discard(&this, dirty, cx).await {
                this.update_in(cx, |this, window, cx| {
                    if let Some(editor) = this.editor().cloned() {
                        editor.update(cx, |editor, cx| {
                            for panel in &panels {
                                editor.remove_document(panel, window, cx);
                            }
                        });
                        if editor.read(cx).documents().next().is_none() {
                            this.focus_handle.focus(window, cx);
                        }
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn close_solution(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_none() || window.has_active_dialog(cx) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            if Self::confirm_unsaved(&this, cx).await {
                this.update_in(cx, |this, window, cx| {
                    this.finish_session(cx);
                    this.editor = None;
                    this.language = None;
                    this.refresh_recents(window, cx);
                    this.show(Screen::Start, window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// Decides whether the window can close now. If anything needs saving, asks and closes later.
    pub(super) fn allow_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_saving = self.save_lock.try_lock().is_none();
        let is_merging =
            self.editor().is_some_and(|editor| !editor.read(cx).changed_merges(cx).is_empty());
        if !is_saving && !is_merging && self.dirty(cx).is_empty() {
            self.finish_session(cx);
            return true;
        }
        if !window.has_active_dialog(cx) {
            cx.spawn_in(window, async move |this, cx| {
                if Self::confirm_unsaved(&this, cx).await {
                    this.update(cx, |this, cx| this.finish_session(cx)).ok();
                    cx.update(|window, _| window.remove_window()).ok();
                }
            })
            .detach();
        }
        false
    }

    pub(super) fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.allow_close(window, cx) {
            window.remove_window();
        }
    }
}
