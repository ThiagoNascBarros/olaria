//! Comparing two files that Git may know nothing about, and a tab with the saved version
//! (OLARIA-040).

use std::path::{Path, PathBuf};

use gpui_kit::{
    AppContext as _, Context, Div, Entity, InteractiveElement as _, PathPromptOptions, Stateful,
    Window,
};
use olaria_core::{
    editing::document::Document,
    navigation::Filter,
    vcs::git::{self, Side},
};

use super::{Workspace, notify_error};
use crate::actions::CompareWithSaved;
use crate::views::editor::{DiffSource, DocumentPanel};

/// The text of the tab of `path`, when it has unsaved changes.
fn unsaved_text(
    panels: &[Entity<DocumentPanel>],
    path: &Path,
    cx: &gpui_kit::App,
) -> Option<String> {
    let panel = panels.iter().find(|panel| panel.read(cx).document().path() == path)?;
    let panel = panel.read(cx);
    panel.is_dirty().then(|| panel.text(cx).to_string())
}

impl Workspace {
    /// "Comparar com…": the Ir para Tudo box chooses the other file.
    pub(super) fn compare_with(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_go_to_all(Some(Filter::Files), window, cx);
        let Some(open) = &self.go_to_all else { return };
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        open.view.update(cx, |view, cx| view.comparing(format!("Comparar {name} com..."), cx));
        self.go_to.compare = Some(path);
    }

    /// "Procurar…": a file outside the solution, from the system's picker.
    pub(super) fn browse_to_compare(
        &mut self,
        left: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Comparar".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = paths.await;
            this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(right) = paths.into_iter().next() {
                        this.compare_files(left, right, false, window, cx);
                    }
                }
                Ok(Err(error)) => notify_error(format!("{error:#}"), window, cx),
                Ok(Ok(None)) | Err(_) => {}
            })
            .ok();
        })
        .detach();
    }

    /// Compares `left` with `right`, with the text of tabs that have unsaved changes.
    pub(super) fn compare_files(
        &mut self,
        left: PathBuf,
        right: PathBuf,
        ignore_space: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.make_comparison(left, right, ignore_space, true, window, cx);
    }

    /// Compares and shows the tab. With `reveal` false, only updates a tab already showing
    /// the same comparison, leaving the focus where it is.
    fn make_comparison(
        &mut self,
        left: PathBuf,
        right: PathBuf,
        ignore_space: bool,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let panels: Vec<_> = editor.read(cx).documents().cloned().collect();
        let texts = [unsaved_text(&panels, &left, cx), unsaved_text(&panels, &right, cx)];
        let unsaved = [texts[0].is_some(), texts[1].is_some()];
        let source = DiffSource::Files { left: left.clone(), right: right.clone(), ignore_space };
        let comparing = cx.background_spawn(async move {
            let [left_text, right_text] = texts;
            let left = Side { path: &left, text: left_text.as_deref() };
            let right = Side { path: &right, text: right_text.as_deref() };
            git::compare_files(left, right, ignore_space)
        });
        let editor = editor.downgrade();
        self.comparing = Some(cx.spawn_in(window, async move |_, cx| {
            let compared = comparing.await;
            cx.update(|window, cx| match compared {
                Ok(comparison) => {
                    editor
                        .update(cx, |editor, cx| match reveal {
                            true => editor.show_comparison(source, comparison, unsaved, window, cx),
                            false => editor.update_comparison(source, comparison, unsaved, cx),
                        })
                        .ok();
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        }));
    }

    /// "Comparar com a versão salva": the disk on the left, the tab's text on the right.
    pub(super) fn compare_with_saved(
        &mut self,
        panel: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.make_saved_comparison(panel, true, window, cx);
    }

    fn make_saved_comparison(
        &mut self,
        panel: &Entity<DocumentPanel>,
        reveal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = panel.read(cx).document().path().to_path_buf();
        let mine = panel.read(cx).text(cx).to_string();
        let Some(editor) = self.editor().cloned() else { return };
        let comparing = cx.background_spawn({
            let path = path.clone();
            async move {
                let (_, disk) = Document::open(&path).map_err(|error| error.to_string())?;
                git::compare(&path, &disk, &mine).map_err(|error| error.to_string())
            }
        });
        let editor = editor.downgrade();
        self.comparing = Some(cx.spawn_in(window, async move |_, cx| {
            let compared = comparing.await;
            cx.update(|window, cx| match compared {
                Ok(patch) => {
                    editor
                        .update(cx, |editor, cx| match reveal {
                            true => editor.show_diff(DiffSource::Disk(path), patch, window, cx),
                            false => editor.update_diff(DiffSource::Disk(path), patch, cx),
                        })
                        .ok();
                }
                Err(error) => notify_error(error, window, cx),
            })
            .ok();
        }));
    }

    /// After `path` was saved, the comparison on screen that uses it is made again, without
    /// taking the focus from the editor.
    pub(super) fn recompare(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let Some(source) = editor.read(cx).diff().map(|panel| panel.read(cx).source().clone())
        else {
            return;
        };
        match source {
            DiffSource::Files { left, right, ignore_space } if left == path || right == path => {
                self.make_comparison(left, right, ignore_space, false, window, cx);
            }
            DiffSource::Disk(disk) if disk == path => {
                let panel = editor
                    .read(cx)
                    .documents()
                    .find(|panel| panel.read(cx).document().path() == path);
                if let Some(panel) = panel.cloned() {
                    self.make_saved_comparison(&panel, false, window, cx);
                }
            }
            _ => {}
        }
    }

    /// The editor's "Comparar com a versão salva", on the active document.
    pub(super) fn compare_actions(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        root.on_action(cx.listener(|this, _: &CompareWithSaved, window, cx| {
            let active = this.editor().and_then(|editor| editor.read(cx).active().cloned());
            if let Some(panel) = active.filter(|panel| panel.read(cx).is_dirty()) {
                this.compare_with_saved(&panel, window, cx);
            }
        }))
    }
}
