//! Session: open tabs saved per solution.

use std::{path::PathBuf, time::Duration};

use gpui_kit::{App, AppContext as _, AsyncWindowContext, Context, Entity, Task, WeakEntity};
use olaria_core::{
    config::session::{OpenDocument, Session, Unsaved as UnsavedText},
    editing::{document::Document, editorconfig::EditorStyle},
};

use super::{Workspace, git::GitState, notify_error, run::RunState};
use crate::views::editor::EditorView;

impl Workspace {
    pub(super) fn session(&self, cx: &App) -> Option<(PathBuf, Session)> {
        let editor = self.editor()?.read(cx);
        let documents = editor
            .documents()
            // The preview tab is a look at a file, not something to bring back.
            // Nor is code that the C# server wrote, which may not be there next time.
            .filter(|panel| !panel.read(cx).is_preview() && panel.read(cx).metadata().is_none())
            .map(|panel| {
                let panel = panel.read(cx);
                let document = panel.document();
                let (line, column) = panel.cursor(cx);
                OpenDocument {
                    path: document.path().to_path_buf(),
                    cursor: (line - 1, column - 1),
                    unsaved: panel.is_dirty().then(|| UnsavedText {
                        text: panel.text(cx).into(),
                        disk_hash: document.disk_hash(),
                    }),
                    folds: panel.fold_marks(cx),
                }
            })
            .collect();
        let active = editor.active().map(|active| active.read(cx));
        let active = active.filter(|active| active.metadata().is_none());
        let active = active.map(|active| active.document().path().to_path_buf());
        Some((
            editor.solution().path.clone(),
            Session {
                documents,
                active,
                run: editor.run_choice().clone(),
                breakpoints: editor.debugger().read(cx).breakpoints().to_vec(),
                tips: editor.debugger().read(cx).pins().iter().map(|pin| pin.tip.clone()).collect(),
                layout: editor.document_layout(cx),
                show_all_files: editor.explorer().read(cx).show_all(),
                unloaded: editor.unloaded_by_hand(),
                show_unloaded: editor.explorer().read(cx).show_unloaded(),
                bookmarks: editor.bookmarks().read(cx).bookmarks().clone(),
            },
        ))
    }

    /// Saves the tabs and unsaved text shortly after each change, to survive an app or machine
    /// crash.
    pub(super) fn schedule_session_save(&mut self, cx: &mut Context<Self>) {
        // Does not restart the wait: the blinking cursor also notifies, and it would never finish.
        if self.session_task.is_some() {
            return;
        }
        let timer = cx.background_executor().timer(Duration::from_secs(1));
        self.session_task = Some(cx.spawn(async move |this, cx| {
            timer.await;
            if let Ok(saving) = this.update(cx, Self::save_session) {
                saving.await;
            }
            this.update(cx, |this, _| this.session_task = None).ok();
        }));
    }

    pub(super) fn save_session(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let Some((solution, session)) = self.session(cx) else { return Task::ready(()) };
        if session == self.last_session {
            return Task::ready(());
        }
        self.last_session = session.clone();
        let sessions = self.sessions.clone();
        cx.background_spawn(async move {
            // Failing here does not get in the way of work: only the restore stops happening.
            if let Err(error) = sessions.save(&solution, &session) {
                eprintln!("Não foi possível guardar a sessão: {error}");
            }
        })
    }

    /// Ends the open solution's session. What the user did not save here was discarded by them,
    /// so it must not come back later.
    ///
    /// Saves on the UI thread itself: it is little, and the window may be about to close.
    pub(super) fn finish_session(&mut self, cx: &mut Context<Self>) {
        self.session_task = None;
        // With the window closing, none of this would end on its own.
        self.stop_program(cx);
        self.run = RunState::default();
        self.git = GitState::default();
        self.drop_replace_journal();
        if self.editor.as_ref().is_none_or(|open| open.session_observer.is_none()) {
            // The tabs were still being restored: saving now would erase the missing ones.
            return;
        }
        let Some((solution, mut session)) = self.session(cx) else { return };
        for document in &mut session.documents {
            document.unsaved = None;
        }
        if let Err(error) = self.sessions.save(&solution, &session) {
            eprintln!("Não foi possível guardar a sessão: {error}");
        }
    }

    /// Reopens the tabs from the solution's last use. Returns `false` if the session exists
    /// but could not be read.
    pub(super) async fn restore_session(
        this: &WeakEntity<Self>,
        editor: &Entity<EditorView>,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let solution = editor.read_with(cx, |editor, _| editor.solution().path.clone());
        let Ok(sessions) = this.read_with(cx, |this, _| this.sessions.clone()) else {
            return false;
        };
        let loading = cx.background_spawn(async move {
            let loaded = sessions.load(&solution);
            let problem = loaded.as_ref().err().map(ToString::to_string);
            let session = loaded.unwrap_or_default();
            let mut recovered = Vec::new();
            let documents: Vec<_> = session
                .documents
                .into_iter()
                .filter_map(|open| {
                    match Document::open(&open.path) {
                        Ok((document, text)) => Some((open, document, text)),
                        // A deleted file does not come back, but unsaved text must not be lost.
                        Err(_) => {
                            recovered.extend(sessions.recover(&open));
                            None
                        }
                    }
                })
                .map(|(open, document, text)| {
                    let style = EditorStyle::for_file(&open.path);
                    (open, document, text, style)
                })
                .collect();
            let layout = session.layout;
            let show_all = (session.show_all_files, session.show_unloaded, session.unloaded);
            (
                documents,
                session.active,
                session.run,
                (session.breakpoints, session.tips, session.bookmarks),
                layout,
                show_all,
                recovered,
                problem,
            )
        });
        let (
            documents,
            active,
            run,
            (breakpoints, tips, bookmarks),
            layout,
            show_all,
            recovered,
            problem,
        ) = loading.await;
        let (show_all, show_unloaded, unloaded) = show_all;
        let explorer = editor.read_with(cx, |editor, _| editor.explorer().clone());
        explorer.update(cx, |explorer, cx| {
            explorer.set_show_all(show_all, cx);
            explorer.set_show_unloaded(show_unloaded, cx);
        });
        if !unloaded.is_empty() {
            this.update(cx, |this, cx| {
                this.change_unloaded(editor, |set| set.extend(unloaded), cx);
            })
            .ok();
        }
        cx.update(|window, cx| {
            for file in recovered {
                let message = format!(
                    "Um arquivo com alterações não salvas não existe mais. O texto está em {}",
                    file.display()
                );
                notify_error(message, window, cx);
            }
            if let Some(problem) = &problem {
                let message = format!("Não foi possível ler as abas da última vez: {problem}");
                notify_error(message, window, cx);
            }
        })
        .ok();
        let debugger = editor.read_with(cx, |editor, _| editor.debugger().clone());
        debugger.update(cx, |debugger, cx| {
            debugger.set_breakpoints(breakpoints, cx);
            debugger.set_pins(tips, cx);
        });
        let store = editor.read_with(cx, |editor, _| editor.bookmarks().clone());
        store.update(cx, |store, cx| store.set(bookmarks, cx));
        this.update(cx, |this, cx| this.load_run_options(editor, run, cx)).ok();
        editor
            .update_in(cx, |editor, window, cx| {
                let mut panels = Vec::new();
                for (open, mut document, text, style) in documents {
                    if let Some(unsaved) = &open.unsaved {
                        document.set_disk_hash(unsaved.disk_hash);
                    }
                    let panel = editor.create_document(document, text, style, window, cx);
                    panel.update(cx, |panel, cx| {
                        if let Some(unsaved) = open.unsaved {
                            panel.restore_unsaved(unsaved.text, window, cx);
                        }
                        panel.restore_folds(&open.folds, cx);
                        panel.go_to(open.cursor, window, cx);
                    });
                    panels.push(panel);
                }
                editor.restore_layout(layout.as_ref(), panels, window, cx);
                if let Some(panel) = active.and_then(|path| editor.find(&path, cx)) {
                    editor.activate(&panel, window, cx);
                }
            })
            .ok();
        let panels: Vec<_> =
            editor.read_with(cx, |editor, _| editor.documents().cloned().collect());
        this.update(cx, |this, cx| {
            for panel in panels {
                this.attach_language(&panel, cx);
            }
        })
        .ok();
        problem.is_none()
    }
}
