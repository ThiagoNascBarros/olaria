//! Document tabs.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, Window,
    component::dock::{DockPlacement, PanelId, panel_handle},
};
use olaria_core::{
    config::settings::OpenSource,
    editing::{document::Document, editorconfig::EditorStyle},
};

use super::{
    DiffSource, DocumentEvent, DocumentPanel, EditorEvent, EditorView, GitEvent, TestsEvent,
    groups::DocumentTab,
};

impl EditorView {
    /// Text being edited in files with unsaved changes.
    pub fn unsaved_texts(&self, cx: &App) -> HashMap<PathBuf, String> {
        let text = |panel: Entity<DocumentPanel>| {
            let panel = panel.read(cx);
            (panel.document().path().to_path_buf(), panel.text(cx).into())
        };
        self.dirty(cx).into_iter().map(text).collect()
    }

    /// After a rename on disk: tabs of `from`, or of files inside it, and the project to run
    /// now point to the same place in `to`.
    pub fn remap_paths(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let remap = |path: &Path| olaria_core::files::remap(path, from, to);
        for panel in self.documents().cloned().collect::<Vec<_>>() {
            if let Some(new) = remap(panel.read(cx).document().path()) {
                panel.update(cx, |panel, cx| panel.set_path(new, cx));
            }
        }
        if let Some(new) = self.run_choice.project.as_deref().and_then(remap) {
            self.run_choice.project = Some(new);
        }
        self.debugger.update(cx, |debugger, cx| debugger.remap_paths(from, to, cx));
        self.marks.store.update(cx, |store, cx| store.remap_paths(from, to, cx));
        cx.notify();
    }

    pub fn active(&self) -> Option<&Entity<DocumentPanel>> {
        self.active.as_ref()
    }

    pub fn documents(&self) -> impl Iterator<Item = &Entity<DocumentPanel>> {
        self.documents.iter().map(|(document, _)| document)
    }

    /// Tabs with unsaved changes.
    pub fn dirty(&self, cx: &App) -> Vec<Entity<DocumentPanel>> {
        self.documents().filter(|document| document.read(cx).is_dirty()).cloned().collect()
    }

    pub fn find(&self, path: &Path, cx: &App) -> Option<Entity<DocumentPanel>> {
        self.documents().find(|panel| panel.read(cx).document().path() == path).cloned()
    }

    /// Shows the document in a new tab of the active group and moves focus to it. A preview tab
    /// takes the place of the previous preview, and the focus stays where it was, as when clicking
    /// in the "Soluções" tree.
    pub fn add_document(
        &mut self,
        document: Document,
        text: String,
        style: EditorStyle,
        preview: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DocumentPanel> {
        let group = self.active_group(cx);
        if preview && let Some(previous) = self.preview(cx) {
            // Editing promotes the preview, so the one left has nothing to lose.
            self.remove_document(&previous, window, cx);
        }
        let panel = self.create_document(document, text, style, window, cx);
        if preview {
            panel.update(cx, |panel, cx| {
                let mut tab = panel.tab();
                tab.preview = true;
                panel.set_tab(tab, cx);
            });
        }
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(panel.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
        });
        self.place_new_tab(PanelId::from(panel.entity_id()), preview, group, window, cx);
        match preview {
            true => self.show(&panel, window, cx),
            false => self.activate(&panel, window, cx),
        }
        panel
    }

    /// Gives the file peeked in `around` a tab of its own, behind the ones in use, with what was
    /// typed in the peek. Returns the tab if it is new.
    pub fn open_peeked(
        &mut self,
        around: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<DocumentPanel>> {
        let view = around.read(cx).peek()?.clone();
        let (document, saved, style) = {
            let code = view.read(cx).panel()?.read(cx);
            (code.document().clone(), code.saved_text(), code.style().clone())
        };
        let open = self.find(document.path(), cx);
        let is_new = open.is_none();
        let tab = open.unwrap_or_else(|| {
            let (group, active) = (self.active_group(cx), self.active_tab());
            let panel = self.create_document(document, saved.into(), style, window, cx);
            let id = PanelId::from(panel.entity_id());
            self.dock.update(cx, |dock, cx| {
                let handle = panel_handle(panel.clone());
                dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
            });
            self.place_new_tab(id, false, group, window, cx);
            if let Some(active) = active {
                let id = active.id();
                self.dock.update(cx, |dock, cx| dock.select_panel(id, window, cx));
                self.set_active_tab(active, cx);
            }
            panel
        });
        view.update(cx, |view, cx| {
            view.follow(&tab, window, cx);
            window.focus(&view.focus_handle(cx), cx);
        });
        is_new.then_some(tab)
    }

    /// Makes the document panel and follows its events, without putting it in a group.
    pub fn create_document(
        &mut self,
        document: Document,
        text: String,
        style: EditorStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DocumentPanel> {
        let project = self.project_index(document.path());
        let options = self.settings.editor.clone();
        let panel = cx.new(|cx| DocumentPanel::new(document, text, style, &options, window, cx));
        panel.update(cx, |panel, cx| {
            let mut tab = panel.tab();
            tab.project = project;
            panel.set_tab(tab, cx);
        });
        self.color_new_document(&panel, cx);
        let subscriptions = [
            cx.subscribe(&panel, |this, panel, event: &DocumentEvent, cx| match event {
                DocumentEvent::Activated => this.set_active_tab(DocumentTab::Document(panel), cx),
                // Only when nothing is in use, as after closing the active tab.
                DocumentEvent::Shown if this.active.is_none() => {
                    this.set_active_tab(DocumentTab::Document(panel), cx);
                }
                DocumentEvent::Shown => {}
                DocumentEvent::CloseRequested => cx.emit(EditorEvent::CloseRequested(panel)),
                DocumentEvent::Open(path, position) => {
                    cx.emit(EditorEvent::Preview(path.clone(), Some(*position), OpenSource::GoTo));
                }
                DocumentEvent::ShowCommit(commit) => {
                    let source = DiffSource::Commit(commit.clone());
                    cx.emit(EditorEvent::Git(GitEvent::ShowDiff(source)));
                }
                DocumentEvent::CommitDetails(hash) => {
                    let event = GitEvent::ShowCommitDetails(hash.clone());
                    cx.emit(EditorEvent::Git(event));
                }
                DocumentEvent::OpenMerge => {
                    let path = panel.read(cx).document().path().to_path_buf();
                    cx.emit(EditorEvent::Git(GitEvent::OpenMerge(path)));
                }
                DocumentEvent::OpenRevision(revision) => {
                    cx.emit(EditorEvent::OpenRevision(revision.clone()));
                }
                DocumentEvent::RunTests(tests) => {
                    cx.emit(EditorEvent::Tests(TestsEvent::Run(tests.clone())));
                }
                DocumentEvent::PeekShown(code) => cx.emit(EditorEvent::PeekShown(code.clone())),
                DocumentEvent::PeekEdited => cx.emit(EditorEvent::PeekEdited(panel)),
                DocumentEvent::PeekPromoted(path, position) => {
                    cx.emit(EditorEvent::OpenAt(path.clone(), *position));
                }
                DocumentEvent::Refactor(request) => {
                    cx.emit(EditorEvent::Refactor(request.clone()));
                }
                DocumentEvent::StageLines(lines) => {
                    let path = panel.read(cx).document().path().to_path_buf();
                    cx.emit(EditorEvent::Git(GitEvent::StageLines(path, lines.clone())));
                }
                DocumentEvent::GutterClicked(line) if panel.read(cx).is_http() => {
                    cx.emit(EditorEvent::SendRequest(panel, *line));
                }
                DocumentEvent::GutterClicked(line) => {
                    let path = panel.read(cx).document().path().to_path_buf();
                    this.toggle_breakpoint(&path, *line, cx);
                }
                DocumentEvent::Edited => cx.emit(EditorEvent::Edited(panel)),
                DocumentEvent::CursorMoved => cx.emit(EditorEvent::CursorMoved(panel)),
                DocumentEvent::MarkdownPreview => cx.emit(EditorEvent::MarkdownPreview(panel)),
                DocumentEvent::LinesChanged { line, removed, added } => {
                    let path = panel.read(cx).document().path().to_path_buf();
                    cx.emit(EditorEvent::LinesChanged(path, *line, *removed, *added));
                }
                DocumentEvent::Resolve(choice) => {
                    cx.emit(EditorEvent::ResolveSave(panel, *choice));
                }
                DocumentEvent::Zoom(larger) => cx.emit(EditorEvent::Zoom(*larger)),
                DocumentEvent::Promoted | DocumentEvent::FoldsChanged => cx.notify(),
                // The C# service listens to it.
                DocumentEvent::HoldHints(_) => {}
                DocumentEvent::FindElsewhere(next) => {
                    cx.emit(EditorEvent::FindElsewhere(panel, next.clone()));
                }
                DocumentEvent::ReplaceInFiles { query, replacement, scope } => {
                    cx.emit(EditorEvent::ReplaceInFiles {
                        query: query.clone(),
                        replacement: replacement.clone(),
                        scope: *scope,
                    });
                }
            }),
            cx.observe(&panel, |_, _, cx| cx.notify()),
        ];
        let inline_blame = self.settings.git.inline_blame;
        panel.update(cx, |panel, cx| panel.set_inline_blame(inline_blame, cx));
        self.mark_conflicted(&panel, cx);
        self.documents.push((panel.clone(), subscriptions));
        self.sync_explorer_open(cx);
        panel
    }

    /// Index of the solution's project that holds `path`, for the tab colors.
    fn project_index(&self, path: &Path) -> Option<usize> {
        let projects = self.solution.projects();
        projects
            .into_iter()
            .enumerate()
            .map(|(ix, project)| (ix, project.dir()))
            .filter(|(_, dir)| path.starts_with(dir))
            .max_by_key(|(_, dir)| dir.as_os_str().len())
            .map(|(ix, _)| ix)
    }

    pub fn activate(
        &mut self,
        panel: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show(panel, window, cx);
        panel.update(cx, |panel, cx| panel.focus(window, cx));
    }

    /// Brings the tab to the front of its group and makes it the active one, without moving the
    /// focus.
    pub fn show(
        &mut self,
        panel: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        self.dock.update(cx, |dock, cx| dock.select_panel(id, window, cx));
        self.set_active_tab(DocumentTab::Document(panel.clone()), cx);
    }

    pub(super) fn set_active(&mut self, panel: Entity<DocumentPanel>, cx: &mut Context<Self>) {
        let is_new = self.active.as_ref() != Some(&panel);
        let previous = self.active.replace(panel.clone());
        if let Some(previous) = previous.filter(|previous| *previous != panel) {
            cx.emit(EditorEvent::Left(previous));
        }
        self.follow_selection(cx);
        self.sync_explorer_startup(cx);
        if is_new && self.settings.track_active {
            self.sync_explorer(cx);
        }
        cx.notify();
    }

    /// "Sincronizar com o documento ativo": opens the folders down to the active tab's file and
    /// selects it, without taking the focus.
    pub fn sync_explorer(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active.as_ref().map(|a| a.read(cx).document().path().to_path_buf())
        else {
            return;
        };
        let in_solution = olaria_core::editing::search::roots(&self.solution)
            .iter()
            .any(|root| path.starts_with(root));
        match in_solution {
            true => self.explorer.update(cx, |explorer, cx| explorer.reveal(path, cx)),
            false => self.set_note("O arquivo não faz parte da solução.", cx),
        }
    }

    /// The "Arquivos abertos" filter follows the tabs.
    fn sync_explorer_open(&mut self, cx: &mut Context<Self>) {
        let open = self.documents().map(|panel| panel.read(cx).document().path().to_path_buf());
        let open = open.collect();
        self.explorer.update(cx, |explorer, cx| explorer.set_open(open, cx));
    }

    /// Closes the tab without asking. Unsaved changes are lost.
    pub fn remove_document(
        &mut self,
        panel: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for view in self.views_of(panel, cx) {
            self.remove_view(&view, window, cx);
        }
        self.documents.retain(|(document, _)| document != panel);
        let id = PanelId::from(panel.entity_id());
        self.recent.retain(|held| *held != id);
        if self.active.as_ref() == Some(panel) {
            // If a tab remains, the dock activates another one and it notifies.
            self.active = None;
        }
        self.dock.update(cx, |dock, cx| dock.remove_panel(panel.clone(), window, cx));
        self.sync_explorer_open(cx);
        cx.notify();
    }
}
