//! The designer of `.editorconfig` (OLARIA-044): reads the file and the rules of the SDK, writes
//! each change, and tells the C# server.

use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, Context, Entity, Window};
use olaria_core::{
    dotnet::templates::discovery::dotnet_root,
    editing::{
        document::{Document, DocumentError, IfChanged},
        editorconfig_edit::new_file,
    },
    language::style_catalog::{Change, sdk_rules},
};

use super::{Workspace, new_folder::reveal_created, notify_error};
use crate::views::{
    editor::{EditorView, Target, TargetKind},
    editorconfig::{EditorConfigEvent, EditorConfigPanel},
};

pub(super) const NAME: &str = ".editorconfig";

pub(super) fn is_editorconfig(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == NAME)
}

impl Workspace {
    /// Shows the designer, unless the file is already open as text. `false` in that case.
    pub(super) fn show_editorconfig(
        &mut self,
        editor: &Entity<EditorView>,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !is_editorconfig(path) || editor.read(cx).find(path, cx).is_some() {
            return false;
        }
        let panel = editor.update(cx, |editor, cx| editor.show_editorconfig(path, window, cx));
        self.load_editorconfig(&panel, window, cx);
        true
    }

    fn load_editorconfig(
        &mut self,
        panel: &Entity<EditorConfigPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = panel.read(cx).path().clone();
        let root = dotnet_root(self.dotnet.program());
        let reading = cx.background_spawn(async move {
            let rules = root.map(|root| sdk_rules(&root)).unwrap_or_default();
            (Document::open(&path), rules)
        });
        let panel = panel.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let (opened, rules) = reading.await;
            panel
                .update_in(cx, |panel, window, cx| match opened {
                    Ok((_, text)) => {
                        panel.set_text(text, cx);
                        panel.set_rules(rules, cx);
                    }
                    Err(error) => notify_error(error.to_string(), window, cx),
                })
                .ok();
        })
        .detach();
    }

    pub(super) fn on_editorconfig_event(
        &mut self,
        editor: &Entity<EditorView>,
        panel: &Entity<EditorConfigPanel>,
        event: &EditorConfigEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditorConfigEvent::Write(change) => {
                self.write_editorconfig(panel, change.clone(), true, window, cx);
            }
            EditorConfigEvent::Undo(change) => {
                self.write_editorconfig(panel, change.clone(), false, window, cx);
            }
            EditorConfigEvent::OpenAsText => {
                let path = panel.read(cx).path().clone();
                editor.update(cx, |editor, cx| editor.close_editorconfig(panel, window, cx));
                // With a place, a file always opens as text.
                self.open_file(editor, path, Some((0, 0)), window, cx);
            }
            // The editor closes it.
            EditorConfigEvent::CloseRequested => {}
        }
    }

    fn write_editorconfig(
        &mut self,
        panel: &Entity<EditorConfigPanel>,
        change: Change,
        can_undo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = panel.read(cx).path().clone();
        let lock = self.save_lock.clone();
        let writing = cx.background_spawn({
            let path = path.clone();
            // One at a time: each starts from what the last one wrote.
            async move {
                let _guard = lock.lock().await;
                write(&path, &change)
            }
        });
        let panel = panel.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let written = writing.await;
            this.update_in(cx, |this, window, cx| match written {
                Ok((text, undo)) => {
                    panel
                        .update(cx, |panel, cx| {
                            panel.written(text, can_undo.then_some(undo), cx);
                        })
                        .ok();
                    this.on_style_changed(&path, cx);
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// After something other than the designer wrote `path`, which may not be one of these files.
    pub(super) fn on_rules_written(
        &mut self,
        editor: &Entity<EditorView>,
        path: &PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !is_editorconfig(path) {
            return;
        }
        if let Some(panel) = editor.read(cx).editorconfig(path, cx) {
            self.load_editorconfig(&panel, window, cx);
        }
        self.on_style_changed(path, cx);
    }

    /// The server reads the rules again, and the open files get their errors by them.
    pub(super) fn on_style_changed(&mut self, path: &PathBuf, cx: &mut Context<Self>) {
        if let Some((language, _)) = &self.language {
            language.update(cx, |language, cx| {
                language.did_change_files(std::slice::from_ref(path));
                language.refresh_all(cx);
            });
        }
        self.refresh(cx);
    }

    /// "Novo EditorConfig": creates the file in the folder clicked, or opens the one there.
    pub(super) fn new_editorconfig(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = match target.kind {
            TargetKind::Folder => Some(target.path.as_path()),
            _ if target.path.is_dir() => Some(target.path.as_path()),
            _ => target.path.parent(),
        };
        let Some(path) = folder.map(|folder| folder.join(NAME)) else { return };
        let creating = cx.background_spawn({
            let path = path.clone();
            async move { create(&path) }
        });
        let editor = editor.clone();
        cx.spawn_in(window, async move |this, cx| {
            let created = creating.await;
            this.update_in(cx, |this, window, cx| match created {
                Ok(()) => {
                    reveal_created(&editor.downgrade(), path.clone(), cx);
                    this.on_style_changed(&path, cx);
                    this.open_file(&editor, path, None, window, cx);
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }
}

fn write(path: &Path, change: &Change) -> Result<(String, Change), DocumentError> {
    let (mut document, text) = Document::open(path)?;
    let after = change.apply(&text);
    document.save(&after, IfChanged::Fail)?;
    Ok((after, change.undo(&text)))
}

fn create(path: &Path) -> std::io::Result<()> {
    match std::fs::File::create_new(path) {
        Ok(mut file) => std::io::Write::write_all(&mut file, new_file().as_bytes()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}
