//! Dock panels: output, problems, debugging, git, tests, packages, terminals and find.

use std::{path::Path, time::Duration};

use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, Pixels, Render, Window,
    component::dock::{DockPlacement, PanelId, panel_handle},
};
use olaria_core::{
    dotnet::Dotnet,
    editing::search::{SearchQuery, SearchResults},
    vcs::git::{Branch, Commit, Status},
};

use super::{
    Attach, AttachPanel, BreakpointList, BreakpointsEvent, DebugPanel, DebugPanelKind, DiffPanel,
    DiffSource, EditorConfigEvent, EditorConfigPanel, EditorEvent, EditorView, ExplorerCommand,
    ExportCsv, GitEvent, PackagesEvent, PackagesPanel, ParallelStacksPanel, ProjectPropertiesPanel,
    PropertiesEvent, QuickScope, ResponsePanel, RevealFile, Target, TargetKind, TerminalCommand,
    TerminalEvent, TerminalPanel, VisualizerPanel,
};

impl EditorView {
    /// Adds the debugging panels, or removes them. The ones the user opened before stay.
    pub fn set_debugging(&mut self, debugging: bool, window: &mut Window, cx: &mut Context<Self>) {
        if debugging {
            for kind in DebugPanelKind::ALL {
                self.debug_panel(kind, false, window, cx);
            }
        } else {
            let panels = std::mem::take(&mut self.debug_panels);
            let (kept, gone): (Vec<_>, Vec<_>) =
                panels.into_iter().partition(|(panel, _)| panel.read(cx).is_kept());
            self.debug_panels = kept;
            for (panel, _) in gone {
                self.dock.update(cx, |dock, cx| dock.remove_panel(panel, window, cx));
            }
        }
        cx.notify();
    }

    /// A panel of the debugger, created if it is not there. `kept`: also without debugging.
    fn debug_panel(
        &mut self,
        kind: DebugPanelKind,
        kept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DebugPanel> {
        let open = self.debug_panels.iter().find(|(panel, _)| panel.read(cx).kind() == kind);
        if let Some((panel, _)) = open {
            return panel.clone();
        }
        let panel = cx.new(|cx| DebugPanel::new(kind, kept, self.debugger.clone(), window, cx));
        let revealing = cx.subscribe(&panel, |_, _, RevealFile(path): &RevealFile, cx| {
            let (kind, path) = (TargetKind::File, path.clone());
            let target = Target { kind, path, project: None, name: None };
            cx.emit(EditorEvent::ExplorerCommand(ExplorerCommand::OpenInFileManager, target));
        });
        let subscription = cx.subscribe(&panel, |_, _, event: &BreakpointsEvent, cx| match event {
            BreakpointsEvent::Open(path, line) => {
                let line = u32::try_from(*line).unwrap_or_default();
                cx.emit(EditorEvent::OpenAt(path.clone(), (line, 0)));
            }
            event => cx.emit(EditorEvent::Breakpoints(event.clone())),
        });
        self.dock.update(cx, |dock, cx| {
            let handle = panel_handle(panel.clone());
            dock.add_panel_view(handle, DockPlacement::Bottom, None, window, cx);
        });
        self.debug_panels.push((panel.clone(), [subscription, revealing]));
        panel
    }

    pub fn show_debug_panel(
        &mut self,
        kind: DebugPanelKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_debugging = self.debugger.read(cx).is_active();
        let panel = self.debug_panel(kind, !is_debugging, window, cx);
        self.show_panel(&panel, DockPlacement::Bottom, window, cx);
        if kind == DebugPanelKind::Immediate {
            let focus = panel.focus_handle(cx);
            focus.focus(window, cx);
        }
    }

    /// Shows a text or a collection of the program in a tab: always the same one for each
    /// expression.
    pub fn show_visualizer(
        &mut self,
        title: gpui_kit::SharedString,
        visual: crate::integrations::debugger::Visual,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.visualizers.retain(|(panel, _)| panel.upgrade().is_some());
        let mut open = self.visualizers.iter().filter_map(|(panel, _)| panel.upgrade());
        if let Some(panel) = open.find(|panel| *panel.read(cx).expression() == title) {
            panel.update(cx, |panel, cx| panel.show(visual, window, cx));
            return self.show_panel(&panel, DockPlacement::Center, window, cx);
        }
        let panel = cx.new(|cx| VisualizerPanel::new(title, visual, window, cx));
        let subscription = cx.subscribe(&panel, |_, _, ExportCsv(name, text): &ExportCsv, cx| {
            cx.emit(EditorEvent::ExportCsv(name.clone(), text.clone()));
        });
        self.visualizers.push((panel.downgrade(), subscription));
        self.dock.update(cx, |dock, cx| {
            let handle = panel_handle(panel.clone());
            dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
        });
        self.show_panel(&panel, DockPlacement::Center, window, cx);
    }

    /// The list in "Pontos de Interrupção", in front.
    pub fn show_breakpoints(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<BreakpointList>> {
        self.show_debug_panel(DebugPanelKind::Breakpoints, window, cx);
        let mut panels = self.debug_panels.iter();
        panels.find_map(|(panel, _)| panel.read(cx).breakpoints().cloned())
    }

    /// "Pilhas Paralelas": the tab with the stacks of all threads.
    pub fn show_parallel_stacks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.parallel_stacks.as_ref().and_then(|panel| panel.upgrade());
        let panel = open.unwrap_or_else(|| {
            let panel = cx.new(|cx| ParallelStacksPanel::new(self.debugger.clone(), cx));
            self.parallel_stacks = Some(panel.downgrade());
            self.dock.update(cx, |dock, cx| {
                let handle = panel_handle(panel.clone());
                dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
            });
            panel
        });
        self.show_panel(&panel, DockPlacement::Center, window, cx);
        panel.focus_handle(cx).focus(window, cx);
    }

    /// "Anexar ao Processo": the tab with the running programs.
    pub fn show_attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.attach.as_ref().and_then(|(panel, _)| panel.upgrade()) {
            panel.update(cx, |panel, cx| panel.refresh(cx));
            self.show_panel(&panel, DockPlacement::Center, window, cx);
            return panel.focus_handle(cx).focus(window, cx);
        }
        let projects = self.solution().projects();
        let projects = projects.iter().map(|project| project.name.clone()).collect();
        let panel = cx.new(|cx| AttachPanel::new(projects, window, cx));
        let subscription = cx.subscribe(&panel, |_, _, Attach(process): &Attach, cx| {
            cx.emit(EditorEvent::Attach(process.clone()));
        });
        self.attach = Some((panel.downgrade(), subscription));
        self.dock.update(cx, |dock, cx| {
            let handle = panel_handle(panel.clone());
            dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
        });
        self.show_panel(&panel, DockPlacement::Center, window, cx);
        panel.focus_handle(cx).focus(window, cx);
    }

    /// The open visualizers, for the tests.
    pub fn visualizers(&self) -> Vec<Entity<VisualizerPanel>> {
        self.visualizers.iter().filter_map(|(panel, _)| panel.upgrade()).collect()
    }

    pub fn set_git(
        &mut self,
        status: Option<Status>,
        branches: Vec<Branch>,
        commits: Vec<Commit>,
        cx: &mut Context<Self>,
    ) {
        self.git.update(cx, |git, cx| git.set(status, branches, cx));
        let last = |commits: &[Commit]| commits.first().map(|commit| commit.hash.clone());
        if last(self.history.read(cx).commits()) != last(&commits) {
            for (panel, _) in &self.documents {
                panel.update(cx, |panel, cx| panel.refresh_blame(Duration::ZERO, cx));
            }
        }
        self.history.update(cx, |history, cx| history.set(commits, cx));
        // The branch also shows in the status bar.
        cx.notify();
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

    pub fn show_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.git.clone(), DockPlacement::Right, window, cx);
    }

    /// Ctrl+;: shows the solution tree and puts the cursor in its search box.
    pub fn search_explorer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.explorer.clone(), DockPlacement::Right, window, cx);
        self.explorer.update(cx, |explorer, cx| explorer.focus_search(window, cx));
    }

    /// Ctrl+[, P and Ctrl+[, O: the tree's filters, from anywhere.
    pub fn toggle_explorer_filter(
        &mut self,
        only: super::Only,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_panel(&self.explorer.clone(), DockPlacement::Right, window, cx);
        self.explorer.update(cx, |explorer, cx| explorer.toggle_only(only, cx));
    }

    pub fn show_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.history.clone(), DockPlacement::Bottom, window, cx);
    }

    pub fn show_response(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ResponsePanel> {
        let panel = match &self.response {
            Some(panel) => panel.clone(),
            None => {
                let panel = cx.new(|cx| ResponsePanel::new(window, cx));
                self.dock.update(cx, |dock, cx| {
                    let handle = panel_handle(panel.clone());
                    dock.add_panel_view(handle, DockPlacement::Bottom, None, window, cx);
                });
                self.response = Some(panel.clone());
                panel
            }
        };
        self.show_panel(&panel, DockPlacement::Bottom, window, cx);
        panel
    }

    pub fn show_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.tests.clone(), DockPlacement::Right, window, cx);
    }

    pub fn show_test_result(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.test_result.clone(), DockPlacement::Bottom, window, cx);
    }

    pub fn add_terminal(
        &mut self,
        command: TerminalCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TerminalPanel> {
        let panel = cx.new(|cx| TerminalPanel::new(command, cx));
        let subscription = cx.subscribe(&panel, |_, panel, event: &TerminalEvent, cx| {
            cx.emit(EditorEvent::Terminal(panel, event.clone()));
        });
        self.terminals.push((panel.clone(), subscription));
        self.dock.update(cx, |dock, cx| {
            let handle = panel_handle(panel.clone());
            dock.add_panel_view(handle, DockPlacement::Bottom, None, window, cx);
        });
        self.show_panel(&panel, DockPlacement::Bottom, window, cx);
        let focus = panel.focus_handle(cx);
        focus.focus(window, cx);
        panel
    }

    pub fn remove_terminal(
        &mut self,
        panel: &Entity<TerminalPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.terminals.retain(|(terminal, _)| terminal != panel);
        self.dock.update(cx, |dock, cx| dock.remove_panel(panel.clone(), window, cx));
        cx.notify();
    }

    pub fn packages(&self) -> Option<&Entity<PackagesPanel>> {
        self.packages.as_ref().map(|(panel, _)| panel)
    }

    /// Shows the packages panel; with `project`, on that project.
    /// The "Instalados" tab of the packages panel, where the updates are.
    pub fn show_installed_packages(&mut self, cx: &mut Context<Self>) {
        if let Some((panel, _)) = &self.packages {
            panel.clone().update(cx, |panel, cx| panel.show_installed(cx));
        }
    }

    pub fn show_packages(
        &mut self,
        dotnet: Dotnet,
        project: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((panel, _)) = &self.packages {
            let panel = panel.clone();
            if let Some(project) = project {
                panel.update(cx, |panel, cx| panel.select_project(project, cx));
            }
            return self.show_panel(&panel, DockPlacement::Center, window, cx);
        }
        let projects = self.solution.projects().into_iter().filter(|project| project.exists);
        let projects = projects.cloned().collect();
        let panel = cx.new(|cx| {
            let mut panel = PackagesPanel::new(dotnet, projects, window, cx);
            if let Some(project) = project {
                panel.select_project(project, cx);
            }
            panel
        });
        let subscription =
            cx.subscribe_in(&panel, window, |this, panel, event, window, cx| match event {
                PackagesEvent::Log(line) => cx.emit(EditorEvent::Log(line.clone())),
                PackagesEvent::CloseRequested => {
                    this.packages = None;
                    this.dock.update(cx, |dock, cx| dock.remove_panel(panel.clone(), window, cx));
                }
            });
        self.packages = Some((panel.clone(), subscription));
        self.dock.update(cx, |dock, cx| {
            let handle = panel_handle(panel.clone());
            dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
        });
        self.show_panel(&panel, DockPlacement::Center, window, cx);
    }

    /// Shows the "Propriedades" tab of the project; `true` when it was just created.
    pub fn show_properties(
        &mut self,
        project: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<ProjectPropertiesPanel>, bool) {
        let open = self.properties.iter().find(|(panel, _)| panel.read(cx).project() == project);
        if let Some((panel, _)) = open {
            let panel = panel.clone();
            self.show_panel(&panel, DockPlacement::Center, window, cx);
            return (panel, false);
        }
        let panel = cx.new(|cx| ProjectPropertiesPanel::new(project, window, cx));
        let subscription =
            cx.subscribe_in(&panel, window, |this, panel, event: &PropertiesEvent, window, cx| {
                if *event == PropertiesEvent::CloseRequested {
                    this.properties.retain(|(open, _)| open != panel);
                    this.dock.update(cx, |dock, cx| dock.remove_panel(panel.clone(), window, cx));
                } else {
                    cx.emit(EditorEvent::ProjectProperties(panel.clone(), event.clone()));
                }
            });
        self.properties.push((panel.clone(), subscription));
        self.dock.update(cx, |dock, cx| {
            let handle = panel_handle(panel.clone());
            dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
        });
        self.show_panel(&panel, DockPlacement::Center, window, cx);
        (panel, true)
    }

    /// Shows the designer of an `.editorconfig`.
    /// The designer of this file, if it is open.
    pub fn editorconfig(&self, path: &Path, cx: &App) -> Option<Entity<EditorConfigPanel>> {
        let mut panels = self.editorconfigs.iter().map(|(panel, _)| panel);
        panels.find(|panel| panel.read(cx).path() == path).cloned()
    }

    pub fn show_editorconfig(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorConfigPanel> {
        let open = self.editorconfigs.iter().find(|(panel, _)| panel.read(cx).path() == path);
        if let Some((panel, _)) = open {
            let panel = panel.clone();
            self.show_panel(&panel, DockPlacement::Center, window, cx);
            return panel;
        }
        let panel = cx.new(|cx| EditorConfigPanel::new(path.to_path_buf(), window, cx));
        let subscription = cx.subscribe_in(
            &panel,
            window,
            |this, panel, event: &EditorConfigEvent, window, cx| match event {
                EditorConfigEvent::CloseRequested => {
                    this.close_editorconfig(panel, window, cx);
                }
                event => cx.emit(EditorEvent::EditorConfig(panel.clone(), event.clone())),
            },
        );
        self.editorconfigs.push((panel.clone(), subscription));
        self.dock.update(cx, |dock, cx| {
            let handle = panel_handle(panel.clone());
            dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
        });
        self.show_panel(&panel, DockPlacement::Center, window, cx);
        panel
    }

    pub fn close_editorconfig(
        &mut self,
        panel: &Entity<EditorConfigPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editorconfigs.retain(|(open, _)| open != panel);
        self.dock.update(cx, |dock, cx| dock.remove_panel(panel.clone(), window, cx));
    }

    /// The properties tab of a project, if open.
    pub fn properties_of(
        &self,
        project: &Path,
        cx: &gpui_kit::App,
    ) -> Option<Entity<ProjectPropertiesPanel>> {
        let open = self.properties.iter().find(|(panel, _)| panel.read(cx).project() == project);
        open.map(|(panel, _)| panel.clone())
    }

    /// Only C# files have breakpoints.
    pub fn toggle_breakpoint(&mut self, path: &Path, line: usize, cx: &mut Context<Self>) {
        if path.extension().is_some_and(|extension| extension == "cs") {
            self.debugger.update(cx, |debugger, cx| debugger.toggle_breakpoint(path, line, cx));
        }
    }

    pub fn show_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.output.clone(), DockPlacement::Bottom, window, cx);
    }

    pub fn show_terminal(
        &mut self,
        terminal: &Entity<TerminalPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_panel(terminal, DockPlacement::Bottom, window, cx);
    }

    pub fn show_problems(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.problems.clone(), DockPlacement::Bottom, window, cx);
    }

    /// Shows the search panel with a ready-made list, such as references.
    pub fn show_locations(
        &mut self,
        title: &str,
        results: SearchResults,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_panel(&self.find.clone(), DockPlacement::Bottom, window, cx);
        self.find.update(cx, |find, cx| find.show_locations(title, results, cx));
    }

    /// Shows the search panel with the text selected in the editor, if any.
    pub fn show_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected =
            self.active.as_ref().map(|active| active.read(cx).editor().read(cx).selected_value());
        self.show_panel(&self.find.clone(), DockPlacement::Bottom, window, cx);
        self.find.update(cx, |find, cx| find.start(selected.unwrap_or_default(), window, cx));
    }

    /// Ctrl+Shift+H: the panel on its "Replace" tab.
    pub fn show_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected =
            self.active.as_ref().map(|active| active.read(cx).editor().read(cx).selected_value());
        self.show_panel(&self.find.clone(), DockPlacement::Bottom, window, cx);
        self.find
            .update(cx, |find, cx| find.start_replace(selected.unwrap_or_default(), window, cx));
    }

    /// The preview of a replacement that the quick bar started in many files.
    pub fn show_replace_preview(
        &mut self,
        query: &SearchQuery,
        replacement: &str,
        scope: QuickScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_panel(&self.find.clone(), DockPlacement::Bottom, window, cx);
        self.find.update(cx, |find, cx| {
            find.start_preview(query, replacement, scope, window, cx);
        });
    }

    pub(super) fn show_panel<P: Render>(
        &mut self,
        panel: &Entity<P>,
        placement: DockPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        self.dock.update(cx, |dock, cx| {
            if placement != DockPlacement::Center && !dock.is_dock_open(placement) {
                dock.toggle_dock(placement, window, cx);
            }
            dock.select_panel(id, window, cx);
        });
    }

    pub fn toggle_dock(
        &mut self,
        placement: DockPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dock.update(cx, |dock, cx| dock.toggle_dock(placement, window, cx));
    }

    /// Sets the size of one dock, such as the bottom one.
    pub fn resize_dock(
        &mut self,
        placement: DockPlacement,
        size: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dock.update(cx, |dock, cx| dock.set_dock_size(placement, size, window, cx));
    }

    /// Keeps the side panels' proportions when the scale changes.
    pub fn scale_docks(&mut self, ratio: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.dock.update(cx, |dock, cx| {
            for placement in [DockPlacement::Right, DockPlacement::Bottom] {
                if let Some(size) = dock.dock_size(placement) {
                    dock.set_dock_size(placement, size * ratio, window, cx);
                }
            }
        });
    }
}
