//! Blame, the history of a file or of some lines, and comparing with the last commit
//! (OLARIA-059).

use std::{
    ops::Range,
    os::unix::fs::DirBuilderExt as _,
    path::{Path, PathBuf},
};

use gpui_kit::{AppContext as _, Context, Div, Entity, InteractiveElement as _, Stateful, Window};
use olaria_core::{
    language::metadata_source::revision_file,
    vcs::git::{self, GitError, Repository, Revision, committed_lines},
};

use super::{Workspace, notify_error};
use crate::{
    actions::{CompareWithUnmodified, ShowFileHistory, ShowSelectionHistory, ToggleBlame},
    views::{
        editor::{DiffSource, DocumentGit, DocumentPanel, EditorView},
        git_repository::FileHistory,
    },
};

/// Writes a version of a file where its tab reads it.
fn write_revision(repository: &Repository, revision: &Revision) -> Result<PathBuf, GitError> {
    let text = repository.revision_text(revision)?;
    let file = revision_file(&revision.hash, &revision.path);
    if let Some(folder) = file.parent() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    }
    std::fs::write(&file, text)?;
    Ok(file)
}

/// The file in the repository, and its lines as the last commit counts them.
fn find_history(
    repository: &Repository,
    path: &Path,
    selection: Option<(String, Range<u32>)>,
) -> Result<FileHistory, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let file = repository
        .relative(path)
        .ok_or_else(|| format!("{name} não está no repositório da solução."))?;
    let Some((text, lines)) = selection else { return Ok(FileHistory { path: file, lines: None }) };
    let committed = repository.head_text(path).map_err(|error| error.to_string())?;
    let lines = committed.and_then(|committed| committed_lines(&committed, &text, lines));
    let lines = lines.ok_or("As linhas selecionadas ainda não estão em nenhum commit.")?;
    Ok(FileHistory { path: file, lines: Some(lines) })
}

impl Workspace {
    pub(super) fn on_document_git(
        &mut self,
        editor: &Entity<EditorView>,
        panel: &Entity<DocumentPanel>,
        command: DocumentGit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            DocumentGit::Blame => panel.update(cx, |panel, cx| panel.toggle_blame(cx)),
            DocumentGit::History => {
                let path = panel.read(cx).document().path().to_path_buf();
                self.show_file_history(editor, path, None, window, cx);
            }
            DocumentGit::SelectionHistory => {
                let panel = panel.read(cx);
                let path = panel.document().path().to_path_buf();
                let selection = (panel.text(cx).to_string(), panel.selected_lines(cx));
                self.show_file_history(editor, path, Some(selection), window, cx);
            }
            DocumentGit::Unmodified => self.compare_with_unmodified(editor, panel, window, cx),
        }
    }

    pub(super) fn show_file_history(
        &mut self,
        editor: &Entity<EditorView>,
        path: PathBuf,
        selection: Option<(String, Range<u32>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.git_repository().cloned() else {
            return notify_error("A solução não está em um repositório Git.", window, cx);
        };
        let finding =
            cx.background_spawn(async move { find_history(&repository, &path, selection) });
        let editor = editor.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let found = finding.await;
            cx.update(|window, cx| match found {
                Ok(history) => {
                    editor
                        .update(cx, |editor, cx| {
                            let panel = editor.show_git_repository(window, cx);
                            panel.update(cx, |panel, cx| panel.show_file(Some(history), cx));
                        })
                        .ok();
                }
                Err(problem) => notify_error(problem, window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// "Comparar com Não Modificado": what is being edited with the last commit.
    fn compare_with_unmodified(
        &mut self,
        editor: &Entity<EditorView>,
        panel: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.git_repository().cloned() else {
            return notify_error("A solução não está em um repositório Git.", window, cx);
        };
        let path = panel.read(cx).document().path().to_path_buf();
        let edited = panel.read(cx).text(cx).to_string();
        let source = DiffSource::Unmodified(path.clone());
        let comparing = cx.background_spawn(async move {
            let committed = repository.head_text(&path).map_err(|error| error.to_string())?;
            let committed = committed.ok_or("O arquivo ainda não está em nenhum commit.")?;
            // As the editor shows it, whatever the line endings are.
            let committed = committed.replace("\r\n", "\n");
            git::compare(&path, &committed, &edited).map_err(|error| error.to_string())
        });
        let editor = editor.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let compared = comparing.await;
            cx.update(|window, cx| match compared {
                Ok(patch) => {
                    editor
                        .update(cx, |editor, cx| editor.show_diff(source, patch, window, cx))
                        .ok();
                }
                Err(problem) => notify_error(problem, window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// "Anotar a revisão anterior": the file as a commit left it, only to read, with its blame.
    pub(super) fn open_revision(
        &mut self,
        editor: &Entity<EditorView>,
        revision: Revision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.git_repository().cloned() else { return };
        let source = repository.clone();
        let wanted = revision.clone();
        let writing = cx.background_spawn(async move { write_revision(&source, &wanted) });
        let editor = editor.clone();
        cx.spawn_in(window, async move |this, cx| {
            let written = writing.await;
            this.update_in(cx, |this, window, cx| match written {
                Ok(file) => {
                    let after = Box::new(
                        move |panel: &Entity<DocumentPanel>,
                              _: &mut Window,
                              cx: &mut gpui_kit::App| {
                            panel.update(cx, |panel, cx| {
                                panel.set_revision(repository, revision, cx);
                            });
                        },
                    );
                    this.open_file_then(&editor, file, None, Some(after), window, cx);
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn file_history_actions(
        root: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        root.on_action(cx.listener(|this, _: &ToggleBlame, window, cx| {
            this.on_active_document_git(DocumentGit::Blame, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ShowFileHistory, window, cx| {
            this.on_active_document_git(DocumentGit::History, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ShowSelectionHistory, window, cx| {
            this.on_active_document_git(DocumentGit::SelectionHistory, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CompareWithUnmodified, window, cx| {
            this.on_active_document_git(DocumentGit::Unmodified, window, cx);
        }))
    }

    fn on_active_document_git(
        &mut self,
        command: DocumentGit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let active = editor.read(cx).active().cloned();
        if let Some(panel) = active {
            self.on_document_git(&editor, &panel, command, window, cx);
        }
    }
}
