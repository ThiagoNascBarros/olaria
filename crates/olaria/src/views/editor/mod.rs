//! Tela do editor: soluções, documentos em abas, saída e barra de status.

mod document;
mod explorer;
mod find;
mod output;
mod problems;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use gpui_kit::{
    Action, App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{DockArea, DockLayout, DockPlacement, DockSkin, PanelId, PanelStyle, panel_handle},
        h_flex,
        input::{Redo, Undo},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::{
    document::Document,
    editorconfig::EditorStyle,
    search::{SearchQuery, SearchResults},
    solution::{DirEntry, Solution},
};

pub use document::{DocumentEvent, DocumentPanel};
pub use explorer::{ExplorerEvent, ExplorerPanel};
pub use find::{FindEvent, FindPanel};
pub use output::OutputPanel;
pub use problems::{OpenProblem, ProblemsPanel};

use crate::{
    actions::{NewProject, OpenProject, Save, SaveAll},
    assets::AppIcon,
    language::FileEdits,
    theme::accents,
};

#[derive(Debug, Clone)]
pub enum EditorEvent {
    LoadDir(PathBuf),
    OpenFile(PathBuf),
    OpenAt(PathBuf, (u32, u32)),
    Search(SearchQuery),
    CloseRequested(Entity<DocumentPanel>),
    ApplyEdits(FileEdits),
}

pub struct EditorView {
    solution: Solution,
    dock: Entity<DockArea>,
    explorer: Entity<ExplorerPanel>,
    output: Entity<OutputPanel>,
    find: Entity<FindPanel>,
    problems: Entity<ProblemsPanel>,
    /// Situação do suporte a C#, para a barra de status.
    language: SharedString,
    documents: Vec<(Entity<DocumentPanel>, [Subscription; 2])>,
    active: Option<Entity<DocumentPanel>>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<EditorEvent> for EditorView {}

impl EditorView {
    pub fn new(solution: Solution, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let explorer = cx.new(|cx| ExplorerPanel::new(solution.clone(), cx));
        let output = cx.new(OutputPanel::new);
        let find = cx.new(|cx| FindPanel::new(solution.root.clone(), window, cx));
        let problems = cx.new(|cx| ProblemsPanel::new(solution.root.clone(), cx));
        let subscriptions = [
            cx.subscribe(&problems, |_, _, OpenProblem(path, position): &OpenProblem, cx| {
                cx.emit(EditorEvent::OpenAt(path.clone(), *position));
            }),
            cx.subscribe(&explorer, |_, _, event: &ExplorerEvent, cx| {
                cx.emit(match event {
                    ExplorerEvent::LoadDir(path) => EditorEvent::LoadDir(path.clone()),
                    ExplorerEvent::OpenFile(path) => EditorEvent::OpenFile(path.clone()),
                });
            }),
            cx.subscribe(&find, |_, _, event: &FindEvent, cx| {
                cx.emit(match event {
                    FindEvent::Search(query) => EditorEvent::Search(query.clone()),
                    FindEvent::Open(path, position) => EditorEvent::OpenAt(path.clone(), *position),
                });
            }),
        ];

        let (dock, skin) = DockSkin::dock_area("editor", None, window, cx);
        skin.set_panel_style(PanelStyle::TabBar, cx);
        dock.update(cx, |dock, cx| {
            let explorer = DockLayout::tabs().panel_view(panel_handle(explorer.clone()), cx);
            dock.set_dock(DockPlacement::Right, explorer, window, cx);
            dock.set_dock_size(DockPlacement::Right, px(320.), window, cx);
            let output = DockLayout::tabs()
                .panel_view(panel_handle(output.clone()), cx)
                .panel_view(panel_handle(problems.clone()), cx)
                .panel_view(panel_handle(find.clone()), cx);
            dock.set_dock(DockPlacement::Bottom, output, window, cx);
            dock.set_dock_size(DockPlacement::Bottom, px(200.), window, cx);
        });

        Self {
            solution,
            dock,
            explorer,
            output,
            find,
            problems,
            language: SharedString::default(),
            documents: Vec::new(),
            active: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn solution(&self) -> &Solution {
        &self.solution
    }

    pub fn explorer(&self) -> &Entity<ExplorerPanel> {
        &self.explorer
    }

    pub fn output(&self) -> &Entity<OutputPanel> {
        &self.output
    }

    pub fn problems(&self) -> &Entity<ProblemsPanel> {
        &self.problems
    }

    pub fn show_problems(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel(&self.problems.clone(), DockPlacement::Bottom, window, cx);
    }

    pub fn set_language_status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.language = text.into();
        cx.notify();
    }

    /// Mostra o painel de busca com uma lista pronta, como a de referências.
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

    /// Texto em edição dos arquivos com alterações não salvas.
    pub fn unsaved_texts(&self, cx: &App) -> HashMap<PathBuf, String> {
        let text = |panel: Entity<DocumentPanel>| {
            let panel = panel.read(cx);
            (panel.document().path().to_path_buf(), panel.text(cx).into())
        };
        self.dirty(cx).into_iter().map(text).collect()
    }

    pub fn find_panel(&self) -> &Entity<FindPanel> {
        &self.find
    }

    /// Mostra o painel de busca com o texto selecionado no editor, se houver.
    pub fn show_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected =
            self.active.as_ref().map(|active| active.read(cx).editor().read(cx).selected_value());
        self.show_panel(&self.find.clone(), DockPlacement::Bottom, window, cx);
        self.find.update(cx, |find, cx| find.start(selected.unwrap_or_default(), window, cx));
    }

    fn show_panel<P: Render>(
        &mut self,
        panel: &Entity<P>,
        placement: DockPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        self.dock.update(cx, |dock, cx| {
            if !dock.is_dock_open(placement) {
                dock.toggle_dock(placement, window, cx);
            }
            dock.select_panel(id, window, cx);
        });
    }

    pub fn active(&self) -> Option<&Entity<DocumentPanel>> {
        self.active.as_ref()
    }

    pub fn documents(&self) -> impl Iterator<Item = &Entity<DocumentPanel>> {
        self.documents.iter().map(|(document, _)| document)
    }

    /// Abas com alterações não salvas.
    pub fn dirty(&self, cx: &App) -> Vec<Entity<DocumentPanel>> {
        self.documents().filter(|document| document.read(cx).is_dirty()).cloned().collect()
    }

    pub fn find(&self, path: &Path, cx: &App) -> Option<Entity<DocumentPanel>> {
        self.documents().find(|panel| panel.read(cx).document().path() == path).cloned()
    }

    pub fn set_dir(
        &mut self,
        path: PathBuf,
        entries: Result<Vec<DirEntry>, SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.explorer.update(cx, |explorer, cx| explorer.set_dir(path, entries, cx));
    }

    /// Mostra o documento em uma aba nova e passa o foco para ela.
    pub fn add_document(
        &mut self,
        document: Document,
        text: String,
        style: EditorStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DocumentPanel> {
        let panel = cx.new(|cx| DocumentPanel::new(document, text, style, window, cx));
        let subscriptions = [
            cx.subscribe(&panel, |this, panel, event: &DocumentEvent, cx| match event {
                DocumentEvent::Activated => {
                    this.active = Some(panel);
                    cx.notify();
                }
                DocumentEvent::CloseRequested => cx.emit(EditorEvent::CloseRequested(panel)),
                DocumentEvent::Open(path, position) => {
                    cx.emit(EditorEvent::OpenAt(path.clone(), *position));
                }
                DocumentEvent::ApplyEdits(edits) => {
                    cx.emit(EditorEvent::ApplyEdits(edits.clone()));
                }
                DocumentEvent::Edited => {}
            }),
            cx.observe(&panel, |_, _, cx| cx.notify()),
        ];
        self.documents.push((panel.clone(), subscriptions));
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
        self.active = Some(panel.clone());
        cx.notify();
    }

    /// Fecha a aba sem perguntar. Alterações não salvas são perdidas.
    pub fn remove_document(
        &mut self,
        panel: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.documents.retain(|(document, _)| document != panel);
        if self.active.as_ref() == Some(panel) {
            // Se sobrar aba, o dock ativa outra e ela avisa.
            self.active = None;
        }
        self.dock.update(cx, |dock, cx| dock.remove_panel(panel.clone(), window, cx));
        cx.notify();
    }

    pub fn toggle_dock(
        &mut self,
        placement: DockPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dock.update(cx, |dock, cx| dock.toggle_dock(placement, window, cx));
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = accents(cx);
        let has_document = self.active.is_some();
        let is_dirty = self.active.as_ref().is_some_and(|active| active.read(cx).is_dirty());
        let any_dirty = !self.dirty(cx).is_empty();
        let button = |id: &'static str, icon: Icon, label: &'static str, action: &dyn Action| {
            let action = action.boxed_clone();
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(label)
                .accessibility_label(label)
                .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
        };
        // Desfazer e refazer agem no que tem foco, que o clique no botão teria levado embora.
        let edit = |id: &'static str, icon: AppIcon, label: &'static str, action: &dyn Action| {
            let (action, active) = (action.boxed_clone(), self.active.clone());
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::new(icon))
                .tooltip(label)
                .accessibility_label(label)
                .disabled(!has_document)
                .on_click(move |_, window, cx| {
                    if let Some(active) = &active {
                        active.update(cx, |active, cx| active.focus(window, cx));
                        window.dispatch_action(action.boxed_clone(), cx);
                    }
                })
        };
        let separator = || div().w(px(1.)).h(px(18.)).mx_1().bg(cx.theme().border);
        h_flex()
            .px_2()
            .pb_1()
            .gap_0p5()
            .child(button(
                "tool-new",
                Icon::new(AppIcon::DocumentAdd),
                "Novo projeto (Ctrl+Shift+N)",
                &NewProject,
            ))
            .child(button(
                "tool-open",
                Icon::new(AppIcon::FolderOpen).text_color(colors.amber),
                "Abrir projeto ou solução (Ctrl+Shift+O)",
                &OpenProject,
            ))
            .child(
                button(
                    "tool-save",
                    Icon::new(AppIcon::Save).when(is_dirty, |icon| icon.text_color(colors.blue)),
                    "Salvar (Ctrl+S)",
                    &Save,
                )
                .disabled(!is_dirty),
            )
            .child(
                button(
                    "tool-save-all",
                    Icon::new(AppIcon::SaveAll)
                        .when(any_dirty, |icon| icon.text_color(colors.blue)),
                    "Salvar tudo (Ctrl+Shift+S)",
                    &SaveAll,
                )
                .disabled(!any_dirty),
            )
            .child(separator())
            .child(edit("tool-undo", AppIcon::Undo, "Desfazer (Ctrl+Z)", &Undo))
            .child(edit("tool-redo", AppIcon::Redo, "Refazer (Ctrl+Y)", &Redo))
    }

    fn render_status(&self, cx: &App) -> impl IntoElement + use<> {
        let bar =
            h_flex().h(px(26.)).px_3().gap_4().text_xs().text_color(cx.theme().muted_foreground);
        let language = self.language.clone();
        let Some(active) = self.active.as_ref().map(|active| active.read(cx)) else {
            return bar.child("Pronto").child(div().flex_1()).child(language);
        };
        let (line, column) = active.cursor(cx);
        let document = active.document();
        bar.child(if active.is_dirty() { "Alterações não salvas" } else { "Pronto" })
            .child(div().flex_1())
            .child(language)
            .child(format!("Ln {line}, Col {column}"))
            .child(document.line_ending().label())
            .child(document.encoding().label())
    }
}

impl Render for EditorView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(self.render_toolbar(cx))
            .child(div().flex_1().min_h_0().px_2().child(self.dock.clone()))
            .child(self.render_status(cx))
    }
}
