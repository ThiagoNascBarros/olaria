//! Find and replace in many files: scopes, the preview, applying it and undoing it.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui_kit::{AppContext as _, Context, Entity, SharedString, WeakEntity, Window};
use olaria_core::editing::{
    replace::{self, ApplyError, ReplacePlan, text_hash},
    replace_journal::ReplaceJournal,
    search::{self, Scope, SearchQuery},
};

use super::Workspace;
use crate::views::editor::{DocumentPanel, EditorView, FindElsewhere, QuickScope};

/// The last replacement in files, while it can be undone.
#[derive(Default)]
pub(super) struct ReplaceState {
    journal: Option<ReplaceJournal>,
    /// Tabs that were open, with their text before and the hash of the text after.
    open: Vec<(WeakEntity<DocumentPanel>, String, u64)>,
    /// Counts journals, which are named by it.
    next_id: u64,
}

impl Workspace {
    fn journal_dir(&self) -> PathBuf {
        self.dirs.state.join("replace-journal")
    }

    /// The files a scope of the bar or the panel covers right now.
    pub(super) fn resolve_scope(
        editor: &EditorView,
        scope: QuickScope,
        cx: &gpui_kit::App,
    ) -> Scope {
        let solution = editor.solution();
        let active = editor.active().map(|panel| panel.read(cx).document().path().to_path_buf());
        match (scope, active) {
            (QuickScope::Document | QuickScope::Selection, Some(path)) => Scope::Document(path),
            (QuickScope::OpenDocuments, _) => Scope::OpenDocuments(
                editor
                    .documents()
                    .map(|panel| panel.read(cx).document().path().to_path_buf())
                    .collect(),
            ),
            (QuickScope::Project, Some(path)) => {
                // The innermost project, for a project inside another one's folder.
                let project = solution
                    .projects()
                    .into_iter()
                    .filter(|project| path.starts_with(project.dir()))
                    .max_by_key(|project| project.dir().components().count());
                match project {
                    Some(project) => Scope::Project(project.dir().to_path_buf()),
                    None => Scope::Solution(search::roots(solution)),
                }
            }
            _ => Scope::Solution(search::roots(solution)),
        }
    }

    /// Cancels the running search or preview and returns the flag of the new one.
    fn restart_search(&mut self) -> Arc<AtomicBool> {
        self.search_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = cancel.clone();
        cancel
    }

    pub(super) fn search(
        &mut self,
        editor: &Entity<EditorView>,
        query: SearchQuery,
        scope: QuickScope,
        cx: &mut Context<Self>,
    ) {
        let cancel = self.restart_search();
        let (scope, unsaved) = editor.read_with(cx, |editor, cx| {
            (Self::resolve_scope(editor, scope, cx), editor.unsaved_texts(cx))
        });
        let find = editor.read(cx).find_panel().downgrade();
        let is_cancelled = cancel.clone();
        let timer = cx.background_executor().timer(Duration::from_millis(150));
        cx.spawn(async move |_, cx| {
            // Waits for typing to settle before scanning the disk.
            timer.await;
            if is_cancelled.load(Ordering::Relaxed) {
                return;
            }
            let searching =
                cx.background_spawn(
                    async move { search::search_in(&scope, &query, &unsaved, &cancel) },
                );
            let results = searching.await.map_err(|error| SharedString::from(error.to_string()));
            if !is_cancelled.load(Ordering::Relaxed) {
                find.update(cx, |find, cx| find.set_results(results, cx)).ok();
            }
        })
        .detach();
    }

    pub(super) fn preview_replace(
        &mut self,
        editor: &Entity<EditorView>,
        query: SearchQuery,
        replacement: String,
        scope: QuickScope,
        cx: &mut Context<Self>,
    ) {
        let cancel = self.restart_search();
        let (scope, unsaved) = editor.read_with(cx, |editor, cx| {
            (Self::resolve_scope(editor, scope, cx), editor.unsaved_texts(cx))
        });
        let find = editor.read(cx).find_panel().downgrade();
        let planning = cx.background_spawn({
            let cancel = cancel.clone();
            async move { replace::plan(&scope, &query, &replacement, &unsaved, &cancel) }
        });
        cx.spawn(async move |_, cx| {
            let plan = planning.await.map_err(|error| SharedString::from(error.to_string()));
            if !cancel.load(Ordering::Relaxed) {
                find.update(cx, |find, cx| find.set_preview(plan, cx)).ok();
            }
        })
        .detach();
    }

    /// Open tabs get the edit in the editor, as one undo step each, and become unsaved. Closed
    /// files are written in the background, each only if it is still what the preview showed.
    pub(super) fn apply_replace(
        &mut self,
        editor: &Entity<EditorView>,
        plan: ReplacePlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut changed = Vec::new();
        let mut closed = Vec::new();
        let mut open = Vec::new();
        let mut count = 0;
        let mut files = 0;
        for file in plan.files {
            let Some(panel) = editor.read(cx).find(&file.path, cx) else {
                closed.push(file);
                continue;
            };
            let before = panel.read(cx).text(cx).to_string();
            if text_hash(&before) != file.hash_before {
                changed.push(file.path);
                continue;
            }
            let edits = file.byte_edits();
            count += edits.len();
            files += 1;
            let after = replace::apply_edits(&before, &edits);
            let span = changed_span(&before, &after);
            panel.update(cx, |panel, cx| {
                let new_text =
                    after[span.start..after.len() - (before.len() - span.end)].to_owned();
                panel.apply_edits(vec![(span, new_text)], window, cx);
            });
            open.push((panel.downgrade(), before, text_hash(&after)));
        }

        self.replace.next_id += 1;
        let id = format!("{}-{}", std::process::id(), self.replace.next_id);
        let dir = self.journal_dir();
        let writing = cx.background_spawn(async move {
            let mut journal = ReplaceJournal::new(id);
            let mut changed = Vec::new();
            let mut failed = Vec::new();
            for file in &closed {
                match replace::apply_to_file(file) {
                    Ok(entry) => {
                        journal.count += file.edits.len();
                        journal.entries.push(entry);
                    }
                    Err(ApplyError::Changed(path)) => changed.push(path),
                    Err(error) => failed.push(error.to_string()),
                }
            }
            if !journal.is_empty() {
                // Only for a crash: the journal in memory is what undoes.
                journal.save(&dir).ok();
            }
            (journal, changed, failed)
        });
        let editor = editor.downgrade();
        cx.spawn(async move |this, cx| {
            let (mut journal, mut late, failed) = writing.await;
            changed.append(&mut late);
            let total = count + journal.count;
            let files = files + journal.entries.len();
            journal.count = total;
            this.update(cx, |this, cx| {
                let message = summary(total, files);
                if let Some(old) = this.replace.journal.take() {
                    ReplaceJournal::discard(&this.journal_dir(), &old.id);
                }
                let undo = (total > 0).then(|| SharedString::from(message.clone()));
                this.replace =
                    ReplaceState { journal: Some(journal), open, next_id: this.replace.next_id };
                let Some(editor) = editor.upgrade() else { return };
                editor.update(cx, |editor, cx| {
                    let find = editor.find_panel().clone();
                    find.update(cx, |find, cx| {
                        let mut message = message;
                        for error in &failed {
                            message.push_str(&format!(" · {error}"));
                        }
                        find.set_applied(message.into(), undo.clone(), cx);
                        if !changed.is_empty() {
                            find.set_changed(changed, cx);
                        }
                    });
                    editor.set_replace_undo(undo, cx);
                });
            })
            .ok();
        })
        .detach();
    }

    /// Restores the files of the last replacement that nobody changed since.
    pub(super) fn undo_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        if self.replace.journal.is_none() && self.replace.open.is_empty() {
            editor.read(cx).find_panel().clone().update(cx, |find, cx| {
                find.set_message("Nenhuma substituição em arquivos para desfazer.".into(), cx);
            });
            return;
        }
        let state = std::mem::take(&mut self.replace);
        self.replace.next_id = state.next_id;
        let mut restored = 0;
        let mut kept = Vec::new();
        for (panel, before, after_hash) in state.open {
            let Some(panel) = panel.upgrade() else { continue };
            let text = panel.read(cx).text(cx).to_string();
            if text_hash(&text) != after_hash {
                kept.push(panel.read(cx).name().to_string());
                continue;
            }
            let span = changed_span(&text, &before);
            panel.update(cx, |panel, cx| {
                let old = before[span.start..before.len() - (text.len() - span.end)].to_owned();
                panel.apply_edits(vec![(span, old)], window, cx);
            });
            restored += 1;
        }
        let dir = self.journal_dir();
        let undoing = cx.background_spawn(async move {
            let report = state.journal.as_ref().map(ReplaceJournal::undo).unwrap_or_default();
            if let Some(journal) = &state.journal {
                ReplaceJournal::discard(&dir, &journal.id);
            }
            report
        });
        let editor = editor.downgrade();
        cx.spawn(async move |_, cx| {
            let report = undoing.await;
            restored += report.restored.len();
            kept.extend(report.changed.iter().map(|path| file_name(path)));
            kept.extend(report.failed.iter().map(|(path, _)| file_name(path)));
            let mut message = match restored {
                1 => "1 arquivo restaurado".to_owned(),
                count => format!("{count} arquivos restaurados"),
            };
            if !kept.is_empty() {
                message.push_str(&format!(
                    ". Mudaram depois da substituição e ficaram como estão: {}",
                    kept.join(", ")
                ));
            }
            editor
                .update(cx, |editor, cx| {
                    editor.set_replace_undo(None, cx);
                    editor.find_panel().clone().update(cx, |find, cx| {
                        find.set_message(message.into(), cx);
                    });
                })
                .ok();
        })
        .detach();
    }

    /// Forgets the replacement to undo, as when the solution closes.
    pub(super) fn drop_replace_journal(&mut self) {
        if let Some(journal) = self.replace.journal.take() {
            ReplaceJournal::discard(&self.journal_dir(), &journal.id);
        }
        self.replace.open.clear();
    }

    /// The quick bar went past the last match of a tab: opens the next file with matches.
    pub(super) fn find_elsewhere(
        &mut self,
        editor: &Entity<EditorView>,
        from: &Entity<DocumentPanel>,
        next: FindElsewhere,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cancel = self.restart_search();
        let current = from.read(cx).document().path().to_path_buf();
        let (scope, unsaved) = editor.read_with(cx, |editor, cx| {
            (Self::resolve_scope(editor, next.scope, cx), editor.unsaved_texts(cx))
        });
        let searching = cx.background_spawn({
            let query = next.query.clone();
            async move { search::search_in(&scope, &query, &unsaved, &cancel) }
        });
        let weak = editor.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(results) = searching.await else { return };
            let paths: Vec<_> = results.files.iter().map(|file| file.path.clone()).collect();
            let Some(target) = next_file(&paths, &current, next.forward) else { return };
            let Some(editor) = weak.upgrade() else { return };
            this.update_in(cx, |this, window, cx| {
                let FindElsewhere { query, scope, forward } = next;
                let after: super::files::AfterOpen = Box::new(move |panel, window, cx| {
                    panel.update(cx, |panel, cx| {
                        panel.continue_search(&query, scope, forward, window, cx);
                    });
                });
                this.open_file_then(&editor, target, None, Some(after), window, cx);
            })
            .ok();
        })
        .detach();
    }
}

/// The part of `before` that differs from `after`, as a range of `before`: editing only it keeps
/// the cursor and the folds of the rest.
pub(super) fn changed_span(before: &str, after: &str) -> std::ops::Range<usize> {
    let prefix = before
        .char_indices()
        .zip(after.chars())
        .find(|((_, a), b)| a != b)
        .map_or(before.len().min(after.len()), |((at, _), _)| at);
    let max_suffix = before.len().min(after.len()) - prefix;
    let suffix = before[prefix..]
        .chars()
        .rev()
        .zip(after[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .scan(0, |total, len| {
            *total += len;
            Some(*total)
        })
        .take_while(|total| *total <= max_suffix)
        .last()
        .unwrap_or(0);
    prefix..before.len() - suffix
}

/// The next file with matches after `current`, wrapping around the list.
fn next_file(paths: &[PathBuf], current: &Path, forward: bool) -> Option<PathBuf> {
    let others: Vec<_> = paths.iter().filter(|path| *path != current).collect();
    let found = match forward {
        true => others.iter().find(|path| path.as_path() > current).or(others.first()),
        false => others.iter().rev().find(|path| path.as_path() < current).or(others.last()),
    };
    found.map(|path| (*path).clone())
}

fn summary(count: usize, files: usize) -> String {
    let count = match count {
        1 => "1 substituição".to_owned(),
        count => format!("{count} substituições"),
    };
    match files {
        1 => format!("{count} em 1 arquivo"),
        files => format!("{count} em {files} arquivos"),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_span_covers_only_the_difference() {
        let span = |a: &str, b: &str| changed_span(a, b);
        assert_eq!(span("abc Pedido xyz", "abc Encomenda xyz"), 4..10);
        assert_eq!(span("aaa", "aaa"), 3..3);
        assert_eq!(span("Pedido", "PedidoItem"), 6..6);
        assert_eq!(span("ação", "açao"), 3..5);
        // A repeated letter at the edge must not make the suffix overlap the prefix.
        assert_eq!(span("aa", "a"), 1..2);
    }

    #[test]
    fn next_file_wraps_around() {
        let paths: Vec<PathBuf> = ["/a", "/b", "/c"].iter().map(PathBuf::from).collect();
        assert_eq!(next_file(&paths, Path::new("/b"), true), Some("/c".into()));
        assert_eq!(next_file(&paths, Path::new("/c"), true), Some("/a".into()));
        assert_eq!(next_file(&paths, Path::new("/a"), false), Some("/c".into()));
        assert_eq!(next_file(&paths[..1], Path::new("/a"), true), None);
    }
}
