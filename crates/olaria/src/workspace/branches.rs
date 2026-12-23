//! Connects the branches to the repository (OLARIA-057).

use gpui_kit::{Context, Entity, Window};
use olaria_core::vcs::git::{Checkout, InTheWay};

use super::{Workspace, git::COMMITTING};
use crate::views::editor::{EditorView, GitEvent};

impl Workspace {
    pub(super) fn on_branch_event(
        &mut self,
        event: GitEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GitEvent::Switch(target) => self.switch_to(target, InTheWay::Keep, window, cx),
            GitEvent::SwitchAnyway(target, in_the_way) => {
                self.switch_to(target, in_the_way, window, cx);
            }
            GitEvent::CreateBranch(new) => {
                self.git.leaves_files = new.checkout;
                let target = Checkout::Branch(new.name.clone());
                self.git.switching = new.checkout.then_some(target);
                self.run_git("Criando a branch...", new.checkout, window, cx, move |git| {
                    git.create_branch(&new)
                });
            }
            GitEvent::RenameBranch { branch, new } => {
                self.run_git("Renomeando...", false, window, cx, move |git| {
                    git.rename_branch(&branch, &new)
                });
            }
            GitEvent::DeleteBranch { branch, force } => {
                self.run_git("Excluindo...", false, window, cx, move |git| {
                    git.delete_branch(&branch, force)
                });
            }
            GitEvent::DeleteRemoteBranch { remote, name } => {
                self.run_git_online("Excluindo...", false, window, cx, move |git, network| {
                    git.delete_remote_branch(network, &remote, &name)
                });
            }
            GitEvent::SetUpstream { branch, upstream } => {
                self.run_git("Salvando...", false, window, cx, move |git| {
                    git.set_upstream(&branch, upstream.as_deref())
                });
            }
            GitEvent::Merge(name) => {
                self.run_joining("Mesclando...", window, cx, move |git| git.merge(&name));
            }
            GitEvent::Rebase(name) => {
                self.git.leaves_files = true;
                self.run_joining("Rebaseando...", window, cx, move |git| git.rebase(&name));
            }
            GitEvent::ContinueOperation(operation, message) => {
                self.run_git(COMMITTING, true, window, cx, move |git| {
                    git.continue_operation(&operation, message.as_deref())
                });
            }
            GitEvent::SkipStep(operation) => {
                self.run_git("Pulando...", true, window, cx, move |git| git.skip_step(&operation));
            }
            GitEvent::AbortOperation(operation) => {
                self.git.leaves_files = true;
                self.run_git("Abortando...", true, window, cx, move |git| {
                    git.abort_operation(&operation)
                });
            }
            event => self.on_history_event(event, window, cx),
        }
    }

    fn switch_to(
        &mut self,
        target: Checkout,
        in_the_way: InTheWay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_git_running() {
            return;
        }
        self.git.leaves_files = true;
        self.git.switching = Some(target.clone());
        self.run_git("Trocando de branch...", true, window, cx, move |git| {
            git.checkout(&target, in_the_way)
        });
    }

    /// Closes the tabs, with nothing to save, of files that this branch does not have.
    pub(super) fn close_missing(
        &mut self,
        editor: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repository) = self.git_repository().cloned() else { return };
        let documents: Vec<_> = editor.read(cx).documents().cloned().collect();
        let gone = documents.into_iter().filter(|panel| {
            let panel = panel.read(cx);
            let path = panel.document().path();
            !panel.is_dirty() && path.starts_with(repository.root()) && !path.exists()
        });
        let gone: Vec<_> = gone.collect();
        editor.update(cx, |editor, cx| {
            gone.iter().for_each(|panel| editor.remove_document(panel, window, cx));
        });
    }
}
