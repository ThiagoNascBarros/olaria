//! The solution tree's search and filters, computed in the background.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui_kit::{AppContext as _, Context, Entity, Task};
use olaria_core::editing::{
    search::{self, SearchQuery},
    tree_filter::{TreeFilter, apply},
};

use super::Workspace;
use crate::views::editor::{EditorView, FilterRequest};

/// Typing faster than this does not start a new search.
const DEBOUNCE: Duration = Duration::from_millis(150);

#[derive(Default)]
pub(super) struct TreeSearch {
    /// The solution's files, listed on the first search and again after anything changes.
    index: Option<Arc<Vec<PathBuf>>>,
    /// The search in progress; replacing it cancels it.
    task: Option<Task<()>>,
    cancel: Arc<AtomicBool>,
}

impl TreeSearch {
    /// Something changed on disk: the next search lists the files again.
    pub(super) fn forget_files(&mut self) {
        self.index = None;
    }
}

impl Workspace {
    pub(super) fn filter_explorer(
        &mut self,
        editor: &Entity<EditorView>,
        request: Option<FilterRequest>,
        cx: &mut Context<Self>,
    ) {
        self.tree_search.cancel.store(true, Ordering::Relaxed);
        self.tree_search.task = None;
        let Some(request) = request else { return };
        let cancel = Arc::new(AtomicBool::new(false));
        self.tree_search.cancel = cancel.clone();
        let roots = search::roots(editor.read(cx).solution());
        let (index, unsaved) = (self.tree_search.index.clone(), editor.read(cx).unsaved_texts(cx));
        let explorer = editor.read(cx).explorer().downgrade();
        let timer = cx.background_executor().timer(DEBOUNCE);
        self.tree_search.task = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let computing = cx.background_spawn(async move {
                let files = index.unwrap_or_else(|| Arc::new(search::list_files(&roots)));
                let contents = match request.in_contents && !request.text.is_empty() {
                    true => found_in(&roots, &request.text, &unsaved, &cancel),
                    false => HashSet::new(),
                };
                let filter = TreeFilter {
                    text: request.text,
                    contents,
                    only: request.only,
                    scope: request.scope,
                };
                (apply(&files, &roots, &filter), files)
            });
            let (result, files) = computing.await;
            this.update(cx, |this, _| this.tree_search.index = Some(files)).ok();
            explorer.update(cx, |explorer, cx| explorer.set_result(result, cx)).ok();
        }));
    }
}

/// Files whose text has `text`, as typed, in any case.
fn found_in(
    roots: &[PathBuf],
    text: &str,
    unsaved: &HashMap<PathBuf, String>,
    cancel: &AtomicBool,
) -> HashSet<PathBuf> {
    let query = SearchQuery { text: text.to_owned(), ..SearchQuery::default() };
    match search::search(roots, &query, unsaved, cancel) {
        Ok(results) => results.files.into_iter().map(|file| file.path).collect(),
        Err(_) => HashSet::new(),
    }
}
