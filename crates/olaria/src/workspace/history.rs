//! Connects what fixes the history to the repository (OLARIA-062).

use gpui_kit::{Context, Window};
use olaria_core::vcs::git::{GitError, Repository, ResetMode};

use super::Workspace;
use crate::views::editor::{GitEvent, ResetUndo};

impl Workspace {
    pub(super) fn on_history_event(
        &mut self,
        event: GitEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GitEvent::CherryPick(commits) => {
                self.run_joining("Aplicando...", window, cx, move |git| git.cherry_pick(&commits));
            }
            GitEvent::Revert(commit) => {
                self.git.leaves_files = true;
                self.run_joining("Revertendo...", window, cx, move |git| git.revert(&commit));
            }
            GitEvent::Reset { commit, mode } => self.reset(commit, mode, window, cx),
            GitEvent::UndoReset(ResetUndo { commit, mode, .. }) => {
                if self.is_git_running() {
                    return;
                }
                self.git.offers = Some(None);
                let is_hard = mode == ResetMode::Hard;
                self.run_git("Desfazendo...", is_hard, window, cx, move |git| {
                    git.undo_reset(&commit, mode)
                });
            }
            GitEvent::CreateTag(tag) => {
                self.run_git("Criando a marca...", false, window, cx, move |git| {
                    git.create_tag(&tag)
                });
            }
            GitEvent::DeleteTag(name) => {
                self.run_git("Excluindo...", false, window, cx, move |git| git.delete_tag(&name));
            }
            GitEvent::PushTag { remote, name } => {
                self.run_git_online("Enviando...", false, window, cx, move |git, network| {
                    git.push_tag(network, &remote, &name)
                });
            }
            GitEvent::DeleteRemoteTag { remote, name } => {
                self.run_git_online("Excluindo...", false, window, cx, move |git, network| {
                    git.delete_remote_tag(network, &remote, &name)
                });
            }
            GitEvent::Compare(range) => {
                if let Some(editor) = self.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.show_range(range, window, cx));
                }
            }
            event => self.on_pulls_event(event, window, cx),
        }
    }

    /// Runs a command that may stop at conflicts, and then shows them.
    pub(super) fn run_joining(
        &mut self,
        busy: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        join: impl FnOnce(&Repository) -> Result<(), GitError> + Send + 'static,
    ) {
        self.run_git(busy, true, window, cx, move |git| {
            join(git)?;
            match git.status()?.conflicts.is_empty() {
                true => Ok(()),
                false => Err(GitError::Conflicts),
            }
        });
    }

    fn reset(
        &mut self,
        commit: String,
        mode: ResetMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_git_running() {
            return;
        }
        let Some(editor) = self.editor() else { return };
        let status = editor.read(cx).git().read(cx).status();
        let branch = status.and_then(|it| it.branch.clone()).unwrap_or_else(|| "HEAD".into());
        self.git.offers = Some(Some(ResetUndo { branch, commit: commit.clone(), mode }));
        let is_hard = mode == ResetMode::Hard;
        self.git.leaves_files = is_hard;
        // What a tab has goes with the rest: it would come back on top of the old file.
        self.run_git("Redefinindo...", is_hard, window, cx, move |git| git.reset(&commit, mode));
    }
}
