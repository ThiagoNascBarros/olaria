//! The SDK of the solution: read for the status bar, pinned in `global.json` when the user picks
//! one there.

use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, Context, Entity, Window};
use olaria_core::dotnet::{
    Dotnet,
    global_json::{self, GlobalJsonError, SdkChoice, Unpinned},
};

use super::{Workspace, notify_error};
use crate::{dialogs::confirm_delete_global_json, views::editor::EditorView};

fn delete_file(file: &Path) -> Result<(), GlobalJsonError> {
    std::fs::remove_file(file)
        .map_err(|source| GlobalJsonError::Write { path: file.to_path_buf(), source })
}

fn read_choice(dotnet: &Dotnet, dir: &Path) -> SdkChoice {
    SdkChoice::read(dotnet, dir)
}

impl Workspace {
    /// Reads the SDKs again and shows them in the status bar.
    pub(super) fn load_sdk(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        let dir = editor.read(cx).solution().root.clone();
        let dotnet = self.dotnet.clone();
        let editor = editor.downgrade();
        cx.spawn(async move |_, cx| {
            let choice = cx.background_spawn(async move { read_choice(&dotnet, &dir) }).await;
            editor.update(cx, |editor, cx| editor.set_sdk(Some(choice), cx)).ok();
        })
        .detach();
    }

    /// An SDK from the status bar; `None` takes the pin out of `global.json`.
    pub(super) fn choose_sdk(
        &mut self,
        editor: &Entity<EditorView>,
        version: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir: PathBuf = editor.read(cx).solution().root.clone();
        let pinned = editor.read(cx).sdk().and_then(|sdk| sdk.pinned.clone());
        let editor = editor.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = match version {
                Some(version) => {
                    let dir = dir.clone();
                    cx.background_spawn(async move { global_json::pin(&dir, &version).map(|_| ()) })
                        .await
                }
                None => {
                    let Some(file) = pinned.map(|pinned| pinned.path) else { return };
                    let unpin = {
                        let file = file.clone();
                        cx.background_spawn(async move { global_json::unpin(&file) }).await
                    };
                    match unpin {
                        Ok(Unpinned::WouldBeEmpty) => {
                            if !confirm_delete_global_json(cx).await {
                                return;
                            }
                            cx.background_spawn(async move { delete_file(&file) }).await
                        }
                        Ok(_) => Ok(()),
                        Err(error) => Err(error),
                    }
                }
            };
            this.update_in(cx, |this, window, cx| {
                if let Err(error) = result {
                    notify_error(error.to_string(), window, cx);
                    return;
                }
                this.load_sdk(&editor, cx);
                // The C# server reads the SDK when it starts.
                this.restart_language_with_config(cx);
            })
            .ok();
        })
        .detach();
    }
}
