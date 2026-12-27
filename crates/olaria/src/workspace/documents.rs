//! Saving documents and conflicts with the disk.

use std::path::{Path, PathBuf};

use gpui_kit::{App, AppContext as _, AsyncWindowContext, Context, Entity, WeakEntity, Window};
use olaria_core::editing::{
    document::{Document, DocumentError, IfChanged},
    editorconfig::EditorStyle,
};

use super::{Conflict, Workspace, notify_error};
use crate::{
    dialogs::{Choice, Tone, ask},
    views::editor::DocumentPanel,
};

impl Workspace {
    /// Saves the document. Returns `false` if it still has pending changes.
    pub(super) async fn save_document(
        this: &WeakEntity<Self>,
        panel: &Entity<DocumentPanel>,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let mut if_changed = IfChanged::Fail;
        loop {
            let result = Self::write_document(this, panel, if_changed, true, cx).await;
            match result {
                Ok(()) => return true,
                Err(DocumentError::ChangedOnDisk(path)) => {
                    match Self::ask_conflict(&path, cx).await {
                        Some(Conflict::Overwrite) => if_changed = IfChanged::Overwrite,
                        Some(Conflict::Reload) => return Self::reload(panel, path, cx).await,
                        None => return false,
                    }
                }
                Err(error) => {
                    cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
                    return false;
                }
            }
        }
    }

    /// Saves the document as is. `apply_style` first applies the `.editorconfig` rules.
    pub(super) async fn write_document(
        this: &WeakEntity<Self>,
        panel: &Entity<DocumentPanel>,
        if_changed: IfChanged,
        apply_style: bool,
        cx: &mut AsyncWindowContext,
    ) -> Result<(), DocumentError> {
        // Without the window, there is nothing left to save.
        let Ok(lock) = this.read_with(cx, |this, _| this.save_lock.clone()) else { return Ok(()) };
        {
            let _guard = lock.lock().await;
            if apply_style {
                let path = panel.read_with(cx, |panel, _| panel.document().path().to_path_buf());
                let style = cx.background_spawn(async move { EditorStyle::for_file(&path) }).await;
                cx.update(|window, cx| {
                    panel.update(cx, |panel, cx| panel.apply_style(&style, window, cx));
                })
                .ok();
            }
            let (mut document, text) =
                panel.read_with(cx, |panel, cx| (panel.document().clone(), panel.text(cx)));
            let (result, document, text) = cx
                .background_spawn(async move {
                    let result = document.save(&text, if_changed);
                    (result, document, text)
                })
                .await;
            result?;
            panel.update(cx, |panel, cx| panel.mark_saved(document, text, cx));
        }
        let path = panel.read_with(cx, |panel, _| panel.document().path().to_path_buf());
        this.update_in(cx, |this, window, cx| {
            this.expect_change(&path);
            this.refresh(cx);
            this.refresh_apis(cx);
            // A comparison that uses the file shows what was saved.
            this.recompare(&path, window, cx);
            this.on_launch_settings_saved(&path, window, cx);
        })
        .ok();
        Ok(())
    }

    pub(super) async fn ask_conflict(path: &Path, cx: &mut AsyncWindowContext) -> Option<Conflict> {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
        ask(
            "O arquivo mudou no disco",
            format!(
                "Outro programa alterou {name} depois que você o abriu. Sobrescrever apaga a \
                 alteração dele; recarregar descarta a sua."
            ),
            vec![
                Choice::new("Cancelar", Tone::Neutral, None),
                Choice::new("Recarregar", Tone::Neutral, Some(Conflict::Reload)),
                Choice::new("Sobrescrever", Tone::Danger, Some(Conflict::Overwrite)),
            ],
            cx,
        )
        .await
        .flatten()
    }

    pub(super) async fn reload(
        panel: &Entity<DocumentPanel>,
        path: PathBuf,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let opened = cx.background_spawn(async move { Document::open(&path) }).await;
        cx.update(|window, cx| match opened {
            Ok((document, text)) => {
                panel.update(cx, |panel, cx| panel.replace(document, text, window, cx));
                true
            }
            Err(error) => {
                notify_error(error.to_string(), window, cx);
                false
            }
        })
        .unwrap_or(false)
    }

    pub(super) fn save_all(
        &mut self,
        panels: Vec<Entity<DocumentPanel>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            for panel in panels {
                Self::clean_before_saving(&this, &panel, cx).await;
                Self::save_document(&this, &panel, cx).await;
            }
        })
        .detach();
    }

    pub(super) fn dirty(&self, cx: &App) -> Vec<Entity<DocumentPanel>> {
        self.editor().map(|editor| editor.read(cx).dirty(cx)).unwrap_or_default()
    }
}
