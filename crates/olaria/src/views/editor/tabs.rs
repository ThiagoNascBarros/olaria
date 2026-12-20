//! Document tabs.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, Window,
    component::dock::{DockPlacement, PanelId, panel_handle},
};
use olaria_core::editing::{document::Document, editorconfig::EditorStyle};

use super::{DocumentEvent, DocumentPanel, EditorEvent, EditorView};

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

    /// Shows the document in a new tab and moves focus to it.
    pub fn add_document(
        &mut self,
        document: Document,
        text: String,
        style: EditorStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DocumentPanel> {
        let options = self.settings.editor.clone();
        let panel = cx.new(|cx| DocumentPanel::new(document, text, style, &options, window, cx));
        let subscriptions = [
            cx.subscribe(&panel, |this, panel, event: &DocumentEvent, cx| match event {
                DocumentEvent::Activated => this.set_active(panel, cx),
                DocumentEvent::CloseRequested => cx.emit(EditorEvent::CloseRequested(panel)),
                DocumentEvent::Open(path, position) => {
                    cx.emit(EditorEvent::OpenAt(path.clone(), *position));
                }
                DocumentEvent::ApplyEdits(edits, before) => {
                    cx.emit(EditorEvent::ApplyEdits(edits.clone(), before.clone()));
                }
                DocumentEvent::GutterClicked(line) if panel.read(cx).is_http() => {
                    cx.emit(EditorEvent::SendRequest(panel, *line));
                }
                DocumentEvent::GutterClicked(line) => {
                    let path = panel.read(cx).document().path().to_path_buf();
                    this.toggle_breakpoint(&path, *line, cx);
                }
                DocumentEvent::Edited => cx.emit(EditorEvent::Edited(panel)),
                DocumentEvent::Resolve(choice) => {
                    cx.emit(EditorEvent::ResolveSave(panel, *choice));
                }
                DocumentEvent::Zoom(larger) => cx.emit(EditorEvent::Zoom(*larger)),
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
        self.documents.push((panel.clone(), subscriptions));
        self.sync_explorer_open(cx);
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(panel.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
        });
        self.activate(&panel, window, cx);
        panel
    }

    pub fn activate(
        &mut self,
        panel: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        self.dock.update(cx, |dock, cx| dock.select_panel(id, window, cx));
        panel.update(cx, |panel, cx| panel.focus(window, cx));
        self.set_active(panel.clone(), cx);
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
        self.documents.retain(|(document, _)| document != panel);
        if self.active.as_ref() == Some(panel) {
            // If a tab remains, the dock activates another one and it notifies.
            self.active = None;
        }
        self.dock.update(cx, |dock, cx| dock.remove_panel(panel.clone(), window, cx));
        self.sync_explorer_open(cx);
        cx.notify();
    }
}
