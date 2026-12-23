//! The tab with the pull requests of GitHub (OLARIA-063).

use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, Subscription, Window,
    component::dock::{DockPlacement, panel_handle},
};
use olaria_core::hosting::github::Site;

use super::{EditorEvent, EditorView, GitEvent};
use crate::views::pull_requests::{PullsPage, PullsPanel, hosted};

/// The tab lives on after it closes, with who entered and what was being written.
#[derive(Default)]
pub(super) struct Pulls {
    site: Site,
    panel: Option<(Entity<PullsPanel>, Subscription)>,
    is_open: bool,
}

impl EditorView {
    /// The site with the pull requests, for the tests.
    pub fn set_github(&mut self, site: Site) {
        self.pulls.site = site;
    }

    /// The tab, while it is open.
    pub fn pulls(&self) -> Option<&Entity<PullsPanel>> {
        self.pulls.panel.as_ref().filter(|_| self.pulls.is_open).map(|(panel, _)| panel)
    }

    pub fn show_pulls(&mut self, page: PullsPage, window: &mut Window, cx: &mut Context<Self>) {
        if self.pulls.panel.is_none() {
            let (git, site) = (self.git.clone(), self.pulls.site.clone());
            let panel = cx.new(|cx| PullsPanel::new(git, site, window, cx));
            let subscription = cx.subscribe(&panel, |_, _, event: &GitEvent, cx| {
                cx.emit(EditorEvent::Git(event.clone()));
            });
            self.pulls.panel = Some((panel, subscription));
            self.refresh_pulls(cx);
        }
        let Some((panel, _)) = &self.pulls.panel else { return };
        let panel = panel.clone();
        if !std::mem::replace(&mut self.pulls.is_open, true) {
            self.dock.update(cx, |dock, cx| {
                let handle = panel_handle(panel.clone());
                dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
            });
        }
        self.show_panel(&panel, DockPlacement::Center, window, cx);
        panel.focus_handle(cx).focus(window, cx);
        panel.update(cx, |panel, cx| panel.go(page, window, cx));
    }

    pub(super) fn refresh_pulls(&mut self, cx: &mut Context<Self>) {
        let (Some((panel, _)), Some(source)) = (&self.pulls.panel, &self.git_source) else {
            return;
        };
        let (repository, remotes) = (source.repository.clone(), &source.configuration.remotes);
        panel.update(cx, |panel, cx| panel.set_place(repository, remotes, cx));
    }

    pub fn close_pulls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((panel, _)) = &self.pulls.panel {
            let panel = panel.clone();
            self.pulls.is_open = false;
            self.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
    }

    /// After sending a branch: it may become a pull request.
    pub fn offer_pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(source), Some(status)) = (&self.git_source, self.git.read(cx).status()) else {
            return;
        };
        let Some(branch) = status.branch.clone() else { return };
        let Some((remote, _)) = hosted(&self.pulls.site, &source.configuration.remotes) else {
            return;
        };
        let main = source.repository.main_branch(&remote.name);
        if main.map_or(["main", "master"].contains(&branch.as_str()), |main| main == branch) {
            return;
        }
        let panel = self.pulls.panel.as_ref().map(|(panel, _)| panel.clone());
        match panel.filter(|panel| panel.read(cx).account().is_some()) {
            // With an account, it is possible to know that it already has one.
            Some(panel) => {
                panel.update(cx, |panel, cx| panel.offer(remote.name.clone(), branch, window, cx));
            }
            None => self.git.update(cx, |git, cx| git.offer_pull(branch, cx)),
        }
    }
}
