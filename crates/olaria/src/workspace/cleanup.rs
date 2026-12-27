//! Limpeza de Código (OLARIA-044): the broom on the document, on saving, and on a project or the
//! whole solution.

use crate::views::editor::OutputSource;
use std::{path::PathBuf, time::Duration};

use anyhow::{Result, anyhow};
use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Entity, InteractiveElement, WeakEntity, Window,
};
use olaria_core::{
    editing::{
        document::{Document, IfChanged},
        editorconfig::EditorStyle,
    },
    language::{
        class_view::csharp_files,
        cleanup::{Fixer, is_generated},
    },
    support::process::Cancel,
};

use super::{Workspace, notify_error, replace::changed_span, run::Building};
use crate::{
    actions::{CleanupOnSave, ConfigureCleanup, RunCleanup, UseCleanupProfile},
    integrations::language::Source,
    views::{
        cleanup_profiles::{self, CleanupProfiles},
        editor::{DocumentPanel, EditorView, Target, TargetKind},
    },
};

/// How long saving waits for the server.
const SAVE_TIMEOUT: Duration = Duration::from_secs(3);
const NOT_READY: &str = "O C# ainda não está pronto.";

impl Workspace {
    pub(super) fn cleanup_actions<E: InteractiveElement>(root: E, cx: &mut Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &RunCleanup, window, cx| {
            this.clean_document(window, cx);
        }))
        .on_action(cx.listener(|this, action: &UseCleanupProfile, window, cx| {
            this.change_settings(|it| it.language.cleanup.active = action.0, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CleanupOnSave, window, cx| {
            this.change_settings(
                |it| it.language.cleanup.on_save = !it.language.cleanup.on_save,
                window,
                cx,
            );
        }))
        .on_action(cx.listener(|this, _: &ConfigureCleanup, window, cx| {
            let options = this.settings.language.cleanup.clone();
            let profiles = cx.new(|_| CleanupProfiles::new(options));
            let workspace = cx.weak_entity();
            let on_ok = move |options, window: &mut Window, cx: &mut gpui_kit::App| {
                workspace
                    .update(cx, |this, cx| {
                        this.change_settings(|it| it.language.cleanup = options, window, cx);
                    })
                    .ok();
            };
            cleanup_profiles::open(profiles, on_ok, window, cx);
        }))
    }

    fn note(&self, note: impl Into<gpui_kit::SharedString>, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor() {
            let note = note.into();
            editor.clone().update(cx, |editor, cx| editor.set_note(note, cx));
        }
    }

    fn clean_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, panel)) = self.language_target(window, cx) else { return };
        let fixers = self.settings.language.cleanup.active().to_vec();
        cx.spawn_in(window, async move |this, cx| {
            let cleaned =
                Self::clean_panel(&this, &panel, fixers, Cancel::default(), None, cx).await;
            this.update_in(cx, |this, window, cx| match cleaned {
                Ok(true) => this.note("Limpeza de código concluída.", cx),
                Ok(false) => this.note("Não havia nada para limpar.", cx),
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Cleans the text of a tab, in one undo step. `false` when nothing changed.
    async fn clean_panel(
        this: &WeakEntity<Self>,
        panel: &Entity<DocumentPanel>,
        fixers: Vec<Fixer>,
        cancel: Cancel,
        limit: Option<Duration>,
        cx: &mut AsyncWindowContext,
    ) -> Result<bool> {
        let source = panel.read_with(cx, |panel, cx| Source {
            path: panel.document().path().to_path_buf(),
            text: panel.text(cx).to_string(),
            indent: panel.indent(cx),
        });
        let editable = panel.read_with(cx, |panel, _| panel.metadata().is_none());
        if !editable || source.path.extension().is_none_or(|it| it != "cs") {
            return Err(anyhow!("A limpeza de código só funciona em arquivos C#."));
        }
        let before = source.text.clone();
        let after = Self::clean_source(this, source, fixers, cancel, limit, cx).await?;
        if after == before {
            return Ok(false);
        }
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                if *panel.text(cx) != *before {
                    return Err(anyhow!("O código mudou durante a limpeza. Tente outra vez."));
                }
                let span = changed_span(&before, &after);
                let end = after.len() - (before.len() - span.end);
                panel.apply_edits(vec![(span.clone(), after[span.start..end].into())], window, cx);
                Ok(true)
            })
        })?
    }

    async fn clean_source(
        this: &WeakEntity<Self>,
        source: Source,
        fixers: Vec<Fixer>,
        cancel: Cancel,
        limit: Option<Duration>,
        cx: &mut AsyncWindowContext,
    ) -> Result<String> {
        let cleaning = this.update(cx, |this, cx| {
            let language = this.language.as_ref()?.0.clone();
            language.update(cx, |language, cx| language.clean(source, &fixers, cancel, limit, cx))
        })?;
        cleaning.ok_or_else(|| anyhow!(NOT_READY))?.await
    }

    /// `Ctrl+S` with "ao salvar" on. Never stops the save: without an answer in time, the file is
    /// saved as it is.
    pub(super) async fn clean_before_saving(
        this: &WeakEntity<Self>,
        panel: &Entity<DocumentPanel>,
        cx: &mut AsyncWindowContext,
    ) {
        let options = this.read_with(cx, |this, _| this.settings.language.cleanup.clone());
        let Some(options) = options.ok().filter(|options| options.on_save) else { return };
        let is_csharp = panel.read_with(cx, |panel, _| {
            panel.document().path().extension().is_some_and(|extension| extension == "cs")
        });
        if !is_csharp {
            return;
        }
        let [first, _] = options.profiles;
        let limit = Some(SAVE_TIMEOUT);
        let cleaned = Self::clean_panel(this, panel, first, Cancel::default(), limit, cx).await;
        if let Err(error) = cleaned {
            let note = format!("Salvo sem limpar: {error}");
            this.update(cx, |this, cx| this.note(note, cx)).ok();
        }
    }

    /// "Executar Limpeza de Código" on a project or on the solution: every C# file, one by one.
    pub(super) fn clean_target(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.run.building.is_some() {
            return;
        }
        if !self.language.as_ref().is_some_and(|(language, _)| language.read(cx).is_ready()) {
            return self.note(NOT_READY, cx);
        }
        let solution = editor.read(cx).solution().clone();
        let folder = |file: &PathBuf| Some(file.parent()?.to_path_buf());
        let all: Vec<PathBuf> = solution
            .projects()
            .into_iter()
            .filter(|project| project.exists && solution.is_loaded(&project.file))
            .filter_map(|project| folder(&project.file))
            .collect();
        let chosen = match target.kind {
            TargetKind::Project => folder(&target.path).into_iter().collect(),
            _ => all.clone(),
        };
        let root = solution.path.parent().unwrap_or(&solution.path).to_path_buf();
        let cancel = Cancel::default();
        self.run.building = Some(Building::new(cancel.clone()));
        editor.update(cx, |editor, cx| {
            editor.output().update(cx, |output, cx| {
                output.clear_source(OutputSource::General, cx);
                output.show(OutputSource::General, cx);
            });
            editor.show_output(window, cx);
            editor.set_busy(Some("Limpando código..."), cx);
        });
        let fixers = self.settings.language.cleanup.active().to_vec();
        self.log(
            OutputSource::General,
            format!("Limpeza de Código (Perfil {})", self.cleanup_profile()),
            cx,
        );
        let editor = editor.downgrade();
        self.run.task = Some(cx.spawn_in(window, async move |this, cx| {
            let files = cx.background_spawn(async move {
                let mut files: Vec<_> = Vec::new();
                for folder in &chosen {
                    files.extend(csharp_files(folder, &all));
                }
                files
            });
            let files = files.await;
            let mut changed = Vec::new();
            let mut failed = 0;
            for (index, path) in files.iter().enumerate() {
                if cancel.is_cancelled() {
                    break;
                }
                let shown = path.strip_prefix(&root).unwrap_or(path).display();
                let step = format!("{} de {}: {shown}", index + 1, files.len());
                let open = editor.read_with(cx, |editor, cx| editor.find(path, cx)).ok().flatten();
                let fixers = fixers.clone();
                let cleaned = match &open {
                    Some(panel) => {
                        Self::clean_panel(&this, panel, fixers, cancel.clone(), None, cx).await
                    }
                    None => Self::clean_file(&this, path, fixers, cancel.clone(), cx).await,
                };
                let line = match cleaned {
                    Ok(true) => format!("{step} (alterado)"),
                    Ok(false) => step,
                    Err(_) if cancel.is_cancelled() => break,
                    Err(error) => {
                        failed += 1;
                        format!("{step}: {error}")
                    }
                };
                if line.ends_with("(alterado)") {
                    changed.push(path.clone());
                }
                this.update(cx, |this, cx| this.log(OutputSource::General, line, cx)).ok();
            }
            let end = match cancel.is_cancelled() {
                true => "Limpeza cancelada",
                false => "Limpeza concluída",
            };
            let count = match changed.len() {
                1 => "1 arquivo alterado".to_owned(),
                count => format!("{count} arquivos alterados"),
            };
            let failed = match failed {
                0 => String::new(),
                count => format!(", {count} com erro"),
            };
            this.update(cx, |this, cx| {
                this.log(OutputSource::General, format!("{end}: {count}{failed}."), cx);
                if let Some((language, _)) = &this.language {
                    language.read(cx).did_change_files(&changed);
                }
                this.finish_build(cx);
                this.refresh(cx);
                this.refresh_apis(cx);
            })
            .ok();
        }));
    }

    fn cleanup_profile(&self) -> usize {
        self.settings.language.cleanup.active.min(1) + 1
    }

    /// Cleans a file that has no tab, on the disk.
    async fn clean_file(
        this: &WeakEntity<Self>,
        path: &std::path::Path,
        fixers: Vec<Fixer>,
        cancel: Cancel,
        cx: &mut AsyncWindowContext,
    ) -> Result<bool> {
        let file = path.to_path_buf();
        let opening = cx
            .background_spawn(async move { (Document::open(&file), EditorStyle::for_file(&file)) });
        let (opened, style) = opening.await;
        let (mut document, before) = opened?;
        if is_generated(path, &before) {
            return Ok(false);
        }
        let source = Source {
            path: path.to_path_buf(),
            text: before.clone(),
            indent: (style.indent, style.use_tabs),
        };
        let after = Self::clean_source(this, source, fixers, cancel, None, cx).await?;
        if after == before {
            return Ok(false);
        }
        // Whole or not at all, even if the user cancels now.
        cx.background_spawn(async move { document.save(&after, IfChanged::Fail) }).await?;
        Ok(true)
    }
}
