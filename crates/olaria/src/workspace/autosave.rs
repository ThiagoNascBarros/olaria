//! Salvamento automático.

use std::{collections::HashMap, time::Duration};

use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Entity, EntityId, Task, WeakEntity, Window,
};
use olaria_core::{
    config::settings::AutoSave,
    editing::document::{Document, DocumentError, IfChanged},
    vcs::git,
};

use super::{Workspace, notify_error};
use crate::views::editor::{ConflictChoice, DiffSource, DocumentPanel, SaveProblem};

/// Espera depois da última tecla.
const DELAY: Duration = Duration::from_secs(1);

/// Esperas em andamento, por aba.
pub(super) type Scheduled = HashMap<EntityId, Task<()>>;

impl Workspace {
    pub(super) fn on_document_edited(
        &mut self,
        panel: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.auto_save != AutoSave::AfterDelay || !panel.read(cx).is_dirty() {
            return;
        }
        let document = panel.clone();
        let timer = cx.background_executor().timer(DELAY);
        // Trocar a tarefa recomeça a espera.
        self.auto_saves.insert(
            panel.entity_id(),
            cx.spawn_in(window, async move |this, cx| {
                timer.await;
                // À parte, porque a próxima tecla descarta esta tarefa, e uma gravação
                // interrompida pela metade pareceria obra de outro programa.
                this.update_in(cx, |this, window, cx| {
                    this.auto_save_now(vec![document], window, cx);
                })
                .ok();
            }),
        );
    }

    /// O usuário foi para outra aba ou janela. Grava já, sem esperar.
    pub(super) fn auto_save_now(
        &mut self,
        panels: Vec<Entity<DocumentPanel>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.auto_save == AutoSave::Off {
            return;
        }
        for panel in panels {
            cx.spawn_in(window, async move |this, cx| {
                Self::auto_save(&this, &panel, cx).await;
            })
            .detach();
        }
    }

    /// Grava sem perguntar nada. Um problema aparece na própria aba.
    pub(super) async fn auto_save(
        this: &WeakEntity<Self>,
        panel: &Entity<DocumentPanel>,
        cx: &mut AsyncWindowContext,
    ) {
        let can_save = panel.read_with(cx, |panel, _| {
            panel.is_dirty() && panel.problem() != Some(&SaveProblem::ChangedOnDisk)
        });
        if !can_save {
            return;
        }
        // Recriar um arquivo que alguém apagou é uma decisão do usuário.
        let path = panel.read_with(cx, |panel, _| panel.document().path().to_path_buf());
        if !cx.background_spawn(async move { path.exists() }).await {
            let problem = SaveProblem::Failed("o arquivo não está mais no disco.".into());
            return panel.update(cx, |panel, cx| panel.set_problem(Some(problem), cx));
        }
        // Sem as regras do `.editorconfig`: apagar um espaço que acabou de ser digitado
        // atrapalharia. Elas valem no Ctrl+S.
        if let Err(error) = Self::write_document(this, panel, IfChanged::Fail, false, cx).await {
            panel.update(cx, |panel, cx| panel.set_problem(Some(describe(error)), cx));
        }
    }

    /// Com o salvamento automático, fechar uma aba não precisa perguntar.
    pub(super) async fn auto_save_before_closing(
        this: &WeakEntity<Self>,
        panels: &[Entity<DocumentPanel>],
        cx: &mut AsyncWindowContext,
    ) {
        let is_on = this.read_with(cx, |this, _| this.settings.auto_save != AutoSave::Off);
        if is_on.unwrap_or(false) {
            for panel in panels {
                Self::auto_save(this, panel, cx).await;
            }
        }
    }

    pub(super) fn set_auto_save(
        &mut self,
        choice: AutoSave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_settings(|settings| settings.auto_save = choice, window, cx);
        self.auto_saves.clear();
        let dirty = self.dirty(cx);
        self.auto_save_now(dirty, window, cx);
    }

    pub(super) fn resolve_save_problem(
        &mut self,
        panel: &Entity<DocumentPanel>,
        choice: ConflictChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = panel.clone();
        cx.spawn_in(window, async move |this, cx| {
            let path = panel.read_with(cx, |panel, _| panel.document().path().to_path_buf());
            match choice {
                ConflictChoice::Compare => {
                    let mine = panel.read_with(cx, |panel, cx| panel.text(cx));
                    let comparing = cx.background_spawn({
                        let path = path.clone();
                        async move {
                            let (_, disk) =
                                Document::open(&path).map_err(|error| error.to_string())?;
                            git::compare(&path, &disk, &mine).map_err(|error| error.to_string())
                        }
                    });
                    let compared = comparing.await;
                    this.update_in(cx, |this, window, cx| {
                        match (compared, this.editor().cloned()) {
                            (Ok(patch), Some(editor)) => editor.update(cx, |editor, cx| {
                                editor.show_diff(DiffSource::Disk(path), patch, window, cx);
                            }),
                            (Err(error), _) => notify_error(error, window, cx),
                            _ => {}
                        }
                    })
                    .ok();
                }
                ConflictChoice::UseDisk => {
                    if Self::reload(&panel, path, cx).await {
                        panel.update(cx, |panel, cx| panel.set_problem(None, cx));
                    }
                }
                ConflictChoice::KeepMine => {
                    // Só sobrescreve quem viu o aviso de que o arquivo mudou.
                    let is_conflict = panel.read_with(cx, |panel, _| {
                        panel.problem() == Some(&SaveProblem::ChangedOnDisk)
                    });
                    let if_changed =
                        if is_conflict { IfChanged::Overwrite } else { IfChanged::Fail };
                    let written = Self::write_document(&this, &panel, if_changed, false, cx).await;
                    let problem = written.err().map(describe);
                    panel.update(cx, |panel, cx| panel.set_problem(problem, cx));
                }
            }
        })
        .detach();
    }
}

fn describe(error: DocumentError) -> SaveProblem {
    match error {
        DocumentError::ChangedOnDisk(_) => SaveProblem::ChangedOnDisk,
        error => SaveProblem::Failed(error.to_string().into()),
    }
}
