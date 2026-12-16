//! Ir para arquivo.

use std::path::PathBuf;

use gpui_kit::{AppContext as _, Context, Entity, Window};
use olaria_core::editing::search;

use super::{Open, Workspace};
use crate::views::go_to_file::{FileEntry, GoToFile as GoToFileView, GoToFileEvent};

impl Workspace {
    pub(super) fn show_go_to_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let view = cx.new(|cx| GoToFileView::new(window, cx));
        let subscription = cx.subscribe_in(&view, window, Self::on_go_to_file_event);
        self.go_to_file =
            Some(Open { view: view.clone(), _subscription: subscription, session_observer: None });
        cx.notify();

        let solution = editor.read(cx).solution();
        let (roots, root) = (search::roots(solution), solution.root.clone());
        let listing = cx.background_spawn(async move {
            let entry = |path: PathBuf| FileEntry {
                label: path.strip_prefix(&root).unwrap_or(&path).display().to_string().into(),
                path,
            };
            let mut files: Vec<_> = search::list_files(&roots).into_iter().map(entry).collect();
            files.sort_by(|a, b| a.label.cmp(&b.label));
            files
        });
        cx.spawn(async move |_, cx| {
            let files = listing.await;
            view.update(cx, |view, cx| view.set_files(files, cx));
        })
        .detach();
    }

    pub(super) fn on_go_to_file_event(
        &mut self,
        _: &Entity<GoToFileView>,
        event: &GoToFileEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_to_file = None;
        self.focus_handle.focus(window, cx);
        cx.notify();
        let Some(editor) = self.editor().cloned() else { return };
        let active = editor.read(cx).active().cloned();
        if let Some(active) = &active {
            active.update(cx, |active, cx| active.focus(window, cx));
        }
        match event {
            GoToFileEvent::Go(Some(path), line) => {
                let position = line.map(|line| (line - 1, 0));
                self.open_file(&editor, path.clone(), position, window, cx);
            }
            GoToFileEvent::Go(None, Some(line)) => {
                if let Some(active) = active {
                    active.update(cx, |active, cx| active.go_to((line - 1, 0), window, cx));
                }
            }
            GoToFileEvent::Go(None, None) | GoToFileEvent::Dismiss => {}
        }
    }
}
