//! Connects the pull requests of GitHub to the repository (OLARIA-063).

use gpui_kit::{Context, Window};
use olaria_core::{
    hosting::github::Site,
    vcs::git::{Checkout, InTheWay},
};

use super::Workspace;
use crate::views::{editor::GitEvent, pull_requests::PullsPage};

impl Workspace {
    /// Replaces GitHub, for the tests.
    pub fn set_github(&mut self, site: Site, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, _| editor.set_github(site));
        }
    }

    pub(super) fn show_pulls(
        &mut self,
        page: PullsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| editor.show_pulls(page, window, cx));
        }
    }

    pub(super) fn on_pulls_event(
        &mut self,
        event: GitEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            GitEvent::ShowPulls(page) => self.show_pulls(page, window, cx),
            GitEvent::CheckoutPull { remote, number, branch } => {
                if self.is_git_running() {
                    return;
                }
                self.git.leaves_files = true;
                self.git.switching = Some(Checkout::of_pull(&remote, number, branch.as_deref()));
                self.run_git_online(
                    "Trocando de branch...",
                    true,
                    window,
                    cx,
                    move |git, network| {
                        let target = git.fetch_pull(network, &remote, number, branch.as_deref())?;
                        git.checkout(&target, InTheWay::Keep)
                    },
                );
            }
            _ => {}
        }
    }
}
