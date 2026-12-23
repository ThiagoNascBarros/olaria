//! The Git panel and its tabs: the differences and "Repositório Git".

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, Window,
    component::dock::{DockPlacement, panel_handle},
};
use olaria_core::vcs::git::{Configuration, ConflictFile, Repository, Stash, Status};

use super::{DiffPanel, DiffSource, DocumentPanel, EditorEvent, EditorView, GitEvent, MergePanel};
use crate::views::{
    connection::ConnectionView, git_repository::GitRepositoryPanel, git_settings::GitSettingsPanel,
};

/// The repository of the solution and what its branches and tags were when last read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitSource {
    pub repository: Repository,
    /// From [`Repository::references_state`]. Starts with the commit that is checked out.
    pub state: String,
    /// From [`Repository::index_state`]: what is staged.
    pub index: String,
    pub configuration: Configuration,
}

impl EditorView {
    pub fn set_git(
        &mut self,
        status: Option<Status>,
        stashes: Vec<Stash>,
        source: Option<GitSource>,
        cx: &mut Context<Self>,
    ) {
        let repository = source.as_ref().map(|it| it.repository.clone());
        self.git.update(cx, |git, cx| git.set(status, stashes, repository, cx));
        let head = |source: &Option<GitSource>| {
            source.as_ref().and_then(|it| it.state.lines().next().map(str::to_owned))
        };
        if head(&self.git_source) != head(&source) {
            for (panel, _) in &self.documents {
                panel.update(cx, |panel, cx| panel.refresh_blame(Duration::ZERO, cx));
            }
        }
        if self.git_source.as_ref().map(|it| &it.index) != source.as_ref().map(|it| &it.index) {
            for (panel, _) in &self.documents {
                panel.update(cx, |panel, cx| panel.load_index(cx));
            }
        }
        let configuration = source.as_ref().map(|it| it.configuration.clone());
        self.git_configuration = configuration.unwrap_or_default();
        self.refresh_git_settings(cx);
        self.git_source = source;
        for (panel, _) in &self.documents {
            self.mark_conflicted(panel, cx);
        }
        self.refresh_git_repository(cx);
        self.refresh_range(cx);
        self.refresh_pulls(cx);
        // The branch also shows in the status bar.
        cx.notify();
    }

    /// Says in the tab of a file that it has conflicts.
    pub(super) fn mark_conflicted(&self, panel: &Entity<DocumentPanel>, cx: &mut App) {
        let path = panel.read(cx).document().path().to_path_buf();
        let root = self.git_source.as_ref().map(|source| source.repository.root());
        let relative = root.and_then(|root| path.strip_prefix(root).ok());
        let status = self.git.read(cx).status();
        let is_conflicted = relative.zip(status).is_some_and(|(path, status)| {
            status.conflicts.iter().any(|change| change.path == path)
        });
        panel.update(cx, |panel, cx| panel.set_conflicted(is_conflicted, cx));
    }

    fn refresh_git_repository(&mut self, cx: &mut Context<Self>) {
        if let (Some((panel, _)), Some(source)) = (&self.git_repository, self.git_source.clone()) {
            panel.update(cx, |panel, cx| panel.refresh(source.repository, source.state, cx));
        }
    }

    pub fn git_repository(&self) -> Option<&Entity<GitRepositoryPanel>> {
        self.git_repository.as_ref().map(|(panel, _)| panel)
    }

    /// `Ctrl+0, Ctrl+R`: the tab with the branches and the history.
    pub fn show_git_repository(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<GitRepositoryPanel> {
        let panel = match self.git_repository() {
            Some(panel) => panel.clone(),
            None => {
                let git = self.git.clone();
                let panel = cx.new(|cx| GitRepositoryPanel::new(git, window, cx));
                let subscription = cx.subscribe(&panel, |_, _, event: &GitEvent, cx| {
                    cx.emit(EditorEvent::Git(event.clone()));
                });
                self.git_repository = Some((panel.clone(), subscription));
                self.dock.update(cx, |dock, cx| {
                    let handle = panel_handle(panel.clone());
                    dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
                });
                self.refresh_git_repository(cx);
                panel
            }
        };
        self.show_panel(&panel, DockPlacement::Center, window, cx);
        panel.focus_handle(cx).focus(window, cx);
        panel
    }

    pub fn close_git_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((panel, _)) = self.git_repository.take() {
            self.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
    }

    /// Where what the server asks shows.
    pub fn set_git_connection(
        &mut self,
        connection: Entity<ConnectionView>,
        cx: &mut Context<Self>,
    ) {
        self.git.update(cx, |git, cx| git.set_connection(connection, cx));
    }

    pub fn git_settings(&self) -> Option<&Entity<GitSettingsPanel>> {
        self.git_settings.as_ref().map(|(panel, _)| panel)
    }

    pub(super) fn refresh_git_settings(&mut self, cx: &mut Context<Self>) {
        if let Some((panel, _)) = &self.git_settings {
            let (configuration, options) = (self.git_configuration.clone(), self.settings.git);
            panel.update(cx, |panel, cx| panel.set(configuration, options, cx));
        }
    }

    /// The tab with the remotes and the Git options.
    pub fn show_git_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = match self.git_settings() {
            Some(panel) => panel.clone(),
            None => {
                let git = self.git.clone();
                let panel = cx.new(|cx| GitSettingsPanel::new(git, window, cx));
                let subscription = cx.subscribe(&panel, |_, _, event: &GitEvent, cx| {
                    cx.emit(EditorEvent::Git(event.clone()));
                });
                self.git_settings = Some((panel.clone(), subscription));
                self.dock.update(cx, |dock, cx| {
                    let handle = panel_handle(panel.clone());
                    dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
                });
                self.refresh_git_settings(cx);
                panel
            }
        };
        self.show_panel(&panel, DockPlacement::Center, window, cx);
        panel.focus_handle(cx).focus(window, cx);
    }

    pub fn close_git_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((panel, _)) = self.git_settings.take() {
            self.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
    }

    /// Shows the diffs in their tab, which is always the same one.
    pub fn show_diff(
        &mut self,
        source: DiffSource,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.diff_panel(&source, window, cx);
        panel.update(cx, |panel, cx| panel.show(source, text, cx));
        self.show_panel(&panel, DockPlacement::Center, window, cx);
    }

    /// Shows the comparison of two files in the diffs tab (OLARIA-040).
    pub fn show_comparison(
        &mut self,
        source: DiffSource,
        comparison: olaria_core::vcs::git::Comparison,
        unsaved: [bool; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.diff_panel(&source, window, cx);
        panel.update(cx, |panel, cx| panel.show_comparison(source, comparison, unsaved, cx));
        self.show_panel(&panel, DockPlacement::Center, window, cx);
    }

    /// Updates the comparison, if the tab still shows it, without bringing the tab forward.
    pub fn update_comparison(
        &mut self,
        source: DiffSource,
        comparison: olaria_core::vcs::git::Comparison,
        unsaved: [bool; 2],
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.diff().cloned() {
            panel.update(cx, |panel, cx| {
                if *panel.source() == source {
                    panel.show_comparison(source, comparison, unsaved, cx);
                }
            });
        }
    }

    fn diff_panel(
        &mut self,
        source: &DiffSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DiffPanel> {
        match self.diff() {
            Some(panel) => panel.clone(),
            None => {
                let panel = cx.new(|cx| DiffPanel::new(source.clone(), cx));
                let subscription = cx.subscribe(&panel, |_, _, event: &GitEvent, cx| {
                    cx.emit(EditorEvent::Git(event.clone()));
                });
                self.diff = Some((panel.clone(), subscription));
                self.dock.update(cx, |dock, cx| {
                    let handle = panel_handle(panel.clone());
                    dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
                });
                panel
            }
        }
    }

    /// Updates the diffs, if the tab still shows the same ones.
    pub fn update_diff(&mut self, source: DiffSource, text: String, cx: &mut Context<Self>) {
        if let Some(panel) = self.diff() {
            panel.clone().update(cx, |panel, cx| {
                if *panel.source() == source {
                    panel.show(source, text, cx);
                }
            });
        }
    }

    pub fn close_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((panel, _)) = self.diff.take() {
            self.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
    }

    pub fn merges(&self) -> impl Iterator<Item = &Entity<MergePanel>> {
        self.merges.iter().map(|(panel, _)| panel)
    }

    /// The files whose merge was not accepted yet.
    pub fn changed_merges(&self, cx: &App) -> Vec<String> {
        let merges = self.merges().map(|panel| panel.read(cx));
        merges.filter(|panel| panel.is_changed()).map(MergePanel::name).collect()
    }

    /// Brings the merge editor of a file forward, if it is open.
    pub fn activate_merge(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let open = self.merges().find(|panel| panel.read(cx).path() == path).cloned();
        if let Some(panel) = &open {
            self.show_panel(panel, DockPlacement::Center, window, cx);
            panel.focus_handle(cx).focus(window, cx);
        }
        open.is_some()
    }

    pub fn show_merge(
        &mut self,
        path: PathBuf,
        conflict: ConflictFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.activate_merge(&path, window, cx) {
            return;
        }
        let panel = cx.new(|cx| MergePanel::new(path.clone(), conflict, window, cx));
        let subscription = cx.subscribe(&panel, |_, _, event: &GitEvent, cx| {
            cx.emit(EditorEvent::Git(event.clone()));
        });
        self.merges.push((panel.clone(), subscription));
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(panel_handle(panel), DockPlacement::Center, None, window, cx);
        });
        self.activate_merge(&path, window, cx);
    }

    pub fn close_merge(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.merges().position(|panel| panel.read(cx).path() == path);
        if let Some(place) = place {
            let (panel, _) = self.merges.remove(place);
            self.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
        }
    }

    pub fn show_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.git.clone(), DockPlacement::Right, window, cx);
    }
}
