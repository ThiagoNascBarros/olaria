//! "Espiar Definição", "Ir para Implementação", "Ir para Base", "Ir para Definição de Tipo" and
//! the "Hierarquia" window (OLARIA-042).

use std::{collections::HashMap, path::PathBuf};

use anyhow::Result;
use gpui_kit::{
    AppContext as _, AsyncWindowContext, Context, Div, Entity, InteractiveElement as _, Stateful,
    Task, WeakEntity, Window,
};
use olaria_core::{
    editing::{document::Document, editorconfig::EditorStyle, edits},
    language::{hierarchy::Item, navigation::Target},
};

use super::{Workspace, notify_error};
use crate::{
    actions::{
        GoToBase, GoToImplementation, GoToTypeDefinition, PeekDefinition, ShowCallHierarchy,
        ShowTypeHierarchy,
    },
    integrations::language::{CSharp, Destination},
    views::editor::{DocumentPanel, EditorView, HierarchyEvent, PeekSource, hierarchy::SiteLines},
};

/// Reads the line of each place, from the text being edited when there is one.
fn read_lines(targets: &[Target], unsaved: &HashMap<PathBuf, String>) -> SiteLines {
    let line = |target: &Target| {
        let place = (target.path.clone(), target.range.clone());
        let found = edits::describe_locations(&[place], unsaved);
        let line = found.files.into_iter().next()?.lines.into_iter().next()?;
        Some(((target.path.clone(), target.range.start), line))
    };
    targets.iter().filter_map(line).collect()
}

/// Reads what a peek shows. A file that cannot be read is left out.
fn read_sources(targets: &[Target], unsaved: &HashMap<PathBuf, String>) -> Vec<PeekSource> {
    let lines = read_lines(targets, unsaved);
    let source = |target: &Target| {
        let (document, text) = Document::open(&target.path).ok()?;
        let line = lines.get(&(target.path.clone(), target.range.start))?;
        Some(PeekSource {
            document,
            text,
            style: EditorStyle::for_file(&target.path),
            position: (line.line, line.column),
            preview: line.text.clone(),
            open: None,
        })
    };
    targets.iter().filter_map(source).collect()
}

impl Workspace {
    pub(super) fn definition_actions(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        Self::refactor_actions(root, cx)
            .on_action(cx.listener(|this, _: &PeekDefinition, window, cx| {
                this.peek_definition(window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToImplementation, window, cx| {
                this.go_to_related(Destination::Implementation, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToBase, window, cx| {
                this.go_to_related(Destination::Base, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToTypeDefinition, window, cx| {
                this.go_to_related(Destination::TypeDefinition, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowCallHierarchy, window, cx| {
                this.show_hierarchy(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowTypeHierarchy, window, cx| {
                this.show_hierarchy(true, window, cx);
            }))
    }

    /// Asks about the symbol at the cursor and hands over the places found. Problems and finding
    /// nothing are told in the status bar or in a notification.
    fn find_at_cursor(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl AsyncFnOnce(Entity<EditorView>, Vec<Target>, &mut AsyncWindowContext) + 'static,
    ) {
        let Some((language, panel)) = self.language_target(window, cx) else { return };
        let Some(editor) = self.editor().cloned() else { return };
        let Some(request) = language.read(cx).find(destination, &panel, cx) else { return };
        cx.spawn_in(window, async move |_, cx| match request.await {
            Ok(targets) if targets.is_empty() => {
                let message = match destination {
                    Destination::Definition => "Nenhuma definição encontrada.",
                    Destination::Implementation => "Nenhuma implementação encontrada.",
                    Destination::TypeDefinition => "Nenhuma definição de tipo encontrada.",
                    Destination::Base => "Nenhum membro ou tipo base encontrado.",
                };
                editor.update(cx, |editor, cx| editor.set_note(message, cx));
            }
            Ok(targets) => then(editor, targets, cx).await,
            Err(error) => {
                cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
            }
        })
        .detach();
    }

    fn peek_definition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let around = self.editor().and_then(|editor| editor.read(cx).active().cloned());
        let Some(around) = around else { return };
        self.find_at_cursor(
            Destination::Definition,
            window,
            cx,
            async move |editor, targets, cx| {
                let unsaved = editor.read_with(cx, |editor, cx| editor.unsaved_texts(cx));
                let reading = cx.background_spawn(async move { read_sources(&targets, &unsaved) });
                let mut sources = reading.await;
                editor
                    .update_in(cx, |editor, window, cx| {
                        if sources.is_empty() {
                            editor.set_note("Fonte não disponível.", cx);
                        }
                        for source in &mut sources {
                            source.open = editor.find(source.document.path(), cx);
                        }
                        DocumentPanel::show_peek(&around, sources, window, cx);
                    })
                    .ok();
            },
        );
    }

    /// One place opens; several are listed.
    fn go_to_related(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let word = self
            .language_target(window, cx)
            .map(|(_, panel)| panel.read(cx).word_at_cursor(cx))
            .unwrap_or_default();
        let this = cx.weak_entity();
        self.find_at_cursor(destination, window, cx, async move |editor, targets, cx| {
            let unsaved = editor.read_with(cx, |editor, cx| editor.unsaved_texts(cx));
            let places: Vec<_> = targets.into_iter().map(|it| (it.path, it.range)).collect();
            let results = cx
                .background_spawn(async move { edits::describe_locations(&places, &unsaved) })
                .await;
            this.update_in(cx, |this, window, cx| {
                if let [file] = results.files.as_slice()
                    && let [line] = file.lines.as_slice()
                {
                    let position = Some((line.line, line.column));
                    return this.open_file(&editor, file.path.clone(), position, window, cx);
                }
                let title = match destination {
                    Destination::Implementation => format!("Implementações de {word}"),
                    Destination::Base => format!("Bases de {word}"),
                    _ => format!("Definições de {word}"),
                };
                editor.update(cx, |editor, cx| editor.show_locations(&title, results, window, cx));
            })
            .ok();
        });
    }

    fn show_hierarchy(&mut self, types: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((language, panel)) = self.language_target(window, cx) else { return };
        let Some(asking) = language.read(cx).hierarchy_at_cursor(types, &panel, cx) else { return };
        self.start_hierarchy(types, asking, window, cx);
    }

    fn start_hierarchy(
        &mut self,
        types: bool,
        asking: impl Future<Output = Result<Option<Item>>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        cx.spawn_in(window, async move |_, cx| match asking.await {
            Ok(Some(item)) => {
                let lines = Self::lines_of(&editor, vec![item.target.clone()], cx).await;
                editor
                    .update_in(cx, |editor, window, cx| {
                        editor.show_hierarchy(item, types, lines, window, cx);
                    })
                    .ok();
            }
            Ok(None) => editor.update(cx, |editor, cx| {
                editor.set_note("O cursor não está num membro nem num tipo.", cx);
            }),
            Err(error) => {
                cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
            }
        })
        .detach();
    }

    fn lines_of(
        editor: &Entity<EditorView>,
        targets: Vec<Target>,
        cx: &mut AsyncWindowContext,
    ) -> Task<SiteLines> {
        let unsaved = editor.read_with(cx, |editor, cx| editor.unsaved_texts(cx));
        cx.background_spawn(async move { read_lines(&targets, &unsaved) })
    }

    pub(super) fn on_hierarchy_event(
        &mut self,
        editor: &Entity<EditorView>,
        event: &HierarchyEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let language: Option<Entity<CSharp>> =
            self.language.as_ref().map(|(language, _)| language.clone());
        match event {
            HierarchyEvent::Open(path, position) => {
                self.open_file(editor, path.clone(), Some(*position), window, cx);
            }
            HierarchyEvent::Refresh { path, at, types } => {
                let place = (path.clone(), *at);
                let asking = language.and_then(|it| it.read(cx).hierarchy_at(*types, place));
                if let Some(asking) = asking {
                    self.start_hierarchy(*types, asking, window, cx);
                }
            }
            HierarchyEvent::Ask(round, question) => {
                let (round, question, editor) = (*round, question.clone(), editor.clone());
                let panel = editor.read(cx).hierarchy().clone();
                let asking = language.and_then(|it| it.read(cx).hierarchy_links(question.clone()));
                cx.spawn_in(window, async move |_: WeakEntity<Self>, cx| {
                    let answer = match asking {
                        Some(asking) => asking.await.ok(),
                        None => None,
                    };
                    let Some(links) = answer else {
                        return panel.update(cx, |panel, cx| panel.failed(round, &question, cx));
                    };
                    let sites = links.iter().flat_map(|link| link.sites.clone()).collect();
                    let lines = Self::lines_of(&editor, sites, cx).await;
                    panel.update(cx, |panel, cx| {
                        panel.answer(round, &question, links, lines, cx);
                    });
                })
                .detach();
            }
        }
    }
}
