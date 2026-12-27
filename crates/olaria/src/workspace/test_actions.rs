//! Playlists, coverage and the options of the menu Testar (OLARIA-068).

use std::path::{Path, PathBuf};

use gpui_kit::{Context, InteractiveElement as _, Stateful, Window};
use olaria_core::dotnet::{playlist, testing::TestId};

use super::{Workspace, notify_error};
use crate::actions::{AnalyzeCoverage, OpenPlaylist, ToggleRunTestsAfterBuild, UseRunSettings};

/// The names already in a playlist and those of `tests`, without repeating any.
fn joined(path: &Path, tests: &[TestId]) -> std::io::Result<Vec<String>> {
    let mut names = match std::fs::read_to_string(path) {
        Ok(text) => playlist::read(&text).unwrap_or_default(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    for name in tests.iter().map(playlist::test_name) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    std::fs::write(path, playlist::write(&names))?;
    Ok(names)
}

fn read_playlist(path: &Path) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    playlist::read(&text).map_err(|error| format!("{}: {error}", path.display()))
}

impl Workspace {
    pub(super) fn test_actions(
        root: Stateful<gpui_kit::Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        root.on_action(cx.listener(|this, _: &AnalyzeCoverage, window, cx| {
            this.analyze_coverage(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleRunTestsAfterBuild, window, cx| {
            this.change_settings(
                |settings| settings.tests.run_after_build = !settings.tests.run_after_build,
                window,
                cx,
            );
        }))
        .on_action(cx.listener(|this, action: &UseRunSettings, window, cx| {
            let chosen = action.0.clone();
            this.change_settings(|settings| settings.tests.run_settings = chosen, window, cx);
        }))
        .on_action(cx.listener(|this, action: &OpenPlaylist, window, cx| {
            this.open_playlist(action.0.clone(), window, cx);
        }))
    }

    /// "Nova lista de reprodução": `PlaylistN.playlist` in the solution folder, shown at once.
    pub(super) fn new_playlist(
        &mut self,
        tests: &[TestId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor() else { return };
        let path = playlist::new_file(&editor.read(cx).solution().root);
        self.add_to_playlist(&path, tests, window, cx);
    }

    pub(super) fn add_to_playlist(
        &mut self,
        path: &Path,
        tests: &[TestId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match joined(path, tests) {
            Ok(names) => self.show_playlist(path.to_path_buf(), names, cx),
            Err(error) => notify_error(error.to_string(), window, cx),
        }
    }

    pub(super) fn open_playlist(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match read_playlist(&path) {
            Ok(names) => {
                self.show_playlist(path, names, cx);
                if let Some(editor) = self.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.show_tests(window, cx));
                }
            }
            Err(error) => notify_error(error, window, cx),
        }
    }

    fn show_playlist(&mut self, path: PathBuf, names: Vec<String>, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let panel = editor.read(cx).tests().clone();
        panel.update(cx, |panel, cx| {
            let mut playlists = panel.playlists().to_vec();
            if !playlists.contains(&path) {
                playlists.push(path.clone());
                playlists.sort();
            }
            let run_settings = panel.run_settings().to_vec();
            panel.set_files(playlists, run_settings, cx);
            panel.set_playlist(Some((path, names)), cx);
        });
        self.refresh(cx);
    }
}
