//! Arquivos do explorador e busca em arquivos.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui_kit::{AppContext as _, Context, Entity, SharedString, Window};
use olaria_core::{
    dotnet::solution::list_dir,
    editing::{
        document::Document,
        editorconfig::EditorStyle,
        search::{self, SearchQuery},
    },
};

use super::{Workspace, notify_error};
use crate::views::editor::EditorView;

impl Workspace {
    pub(super) fn load_dir(
        &mut self,
        editor: &Entity<EditorView>,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let editor = editor.downgrade();
        let listing = cx.background_spawn({
            let path = path.clone();
            async move { list_dir(&path) }
        });
        cx.spawn(async move |_, cx| {
            let entries = listing.await.map_err(|error| SharedString::from(error.to_string()));
            editor.update(cx, |editor, cx| editor.set_dir(path, entries, cx)).ok();
        })
        .detach();
    }

    pub(super) fn open_file(
        &mut self,
        editor: &Entity<EditorView>,
        path: PathBuf,
        position: Option<(u32, u32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = editor.downgrade();
        let opening = cx.background_spawn({
            let path = path.clone();
            async move { (Document::open(&path), EditorStyle::for_file(&path)) }
        });
        cx.spawn_in(window, async move |this, cx| {
            // Um arquivo já aberto só é trazido para a frente, com o texto que está em edição.
            let activate = |editor: &mut EditorView, window: &mut Window, cx: &mut Context<_>| {
                let Some(panel) = editor.find(&path, cx) else { return false };
                editor.activate(&panel, window, cx);
                if let Some(position) = position {
                    panel.update(cx, |panel, cx| panel.go_to(position, window, cx));
                }
                true
            };
            if editor.update_in(cx, activate).unwrap_or(true) {
                return;
            }
            let (opened, style) = opening.await;
            let added = editor.update_in(cx, |editor, window, cx| match opened {
                // Outro duplo clique pode ter aberto o mesmo arquivo durante a leitura.
                Ok(_) if activate(editor, window, cx) => None,
                Ok((document, text)) => {
                    let panel = editor.add_document(document, text, style, window, cx);
                    if let Some(position) = position {
                        panel.update(cx, |panel, cx| panel.go_to(position, window, cx));
                    }
                    Some(panel)
                }
                Err(error) => {
                    notify_error(error.to_string(), window, cx);
                    None
                }
            });
            if let Ok(Some(panel)) = added {
                this.update(cx, |this, cx| this.attach_language(&panel, cx)).ok();
            }
        })
        .detach();
    }

    pub(super) fn search(
        &mut self,
        editor: &Entity<EditorView>,
        query: SearchQuery,
        cx: &mut Context<Self>,
    ) {
        self.search_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = cancel.clone();

        let (roots, unsaved) = editor.read_with(cx, |editor, cx| {
            (search::roots(editor.solution()), editor.unsaved_texts(cx))
        });
        let find = editor.read(cx).find_panel().downgrade();
        let is_cancelled = cancel.clone();
        let timer = cx.background_executor().timer(Duration::from_millis(150));
        cx.spawn(async move |_, cx| {
            // Espera a digitação assentar antes de varrer o disco.
            timer.await;
            if is_cancelled.load(Ordering::Relaxed) {
                return;
            }
            let searching = cx
                .background_spawn(async move { search::search(&roots, &query, &unsaved, &cancel) });
            let results = searching.await.map_err(|error| SharedString::from(error.to_string()));
            if !is_cancelled.load(Ordering::Relaxed) {
                find.update(cx, |find, cx| find.set_results(results, cx)).ok();
            }
        })
        .detach();
    }
}
