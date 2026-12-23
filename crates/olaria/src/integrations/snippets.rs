//! Code snippets and the clipboard ring, shared by every editor tab (OLARIA-036).

use std::path::{Path, PathBuf};

use gpui_kit::{App, ClipboardItem, Global};
use olaria_core::editing::{
    clipboard_ring::ClipboardRing,
    snippets::{self, Catalog, ImportError},
};

pub struct Snippets {
    catalog: Catalog,
    ring: ClipboardRing,
    folder: PathBuf,
    /// Files of the user's folder that do not read, with the reason, for the manager.
    failed: Vec<(PathBuf, String)>,
}

impl Global for Snippets {}

/// Loads the built-in snippets and the user's, from `folder`.
pub fn install(folder: PathBuf, cx: &mut App) {
    let mut store = Snippets {
        catalog: snippets::builtin(),
        ring: ClipboardRing::default(),
        folder,
        failed: Vec::new(),
    };
    store.reload();
    cx.set_global(store);
}

impl Snippets {
    pub fn get(cx: &App) -> Option<&Self> {
        cx.try_global::<Self>()
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn failed(&self) -> &[(PathBuf, String)] {
        &self.failed
    }

    pub fn ring(&self) -> &ClipboardRing {
        &self.ring
    }

    fn reload(&mut self) {
        let failed = self.catalog.load_user(&self.folder);
        self.failed = failed.into_iter().map(|(path, error)| (path, error.to_string())).collect();
    }

    /// Reads the user's folder again, after an import or a change made outside Olaria.
    pub fn refresh(cx: &mut App) {
        if cx.has_global::<Self>() {
            cx.global_mut::<Self>().reload();
        }
    }

    /// Copies a `.snippet` into the user's folder and loads it.
    pub fn import(file: &Path, cx: &mut App) -> Result<PathBuf, ImportError> {
        let folder = cx.global::<Self>().folder.clone();
        let copied = snippets::import(file, &folder)?;
        cx.global_mut::<Self>().reload();
        Ok(copied)
    }

    /// Keeps what was just copied or cut, for `Ctrl+Shift+V`. Runs after the editor's own
    /// command, which is the one that writes the clipboard.
    pub fn remember_clipboard(cx: &mut App) {
        cx.defer(|cx| {
            let text = cx.read_from_clipboard().and_then(|item| item.text());
            if let Some(text) = text
                && cx.has_global::<Self>()
            {
                cx.global_mut::<Self>().ring.push(&text);
            }
        });
    }

    /// The entry `index` of the ring goes back to the clipboard, so `Ctrl+V` pastes it again.
    pub fn take_from_ring(index: usize, cx: &mut App) -> Option<String> {
        let store = cx.try_global::<Self>()?;
        let text = store.ring.get(index)?.to_owned();
        cx.global_mut::<Self>().ring.push(&text);
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        Some(text)
    }
}
