//! "Ir para Tudo" and "Ir para linha".

use std::{path::PathBuf, time::Duration};

use gpui_kit::{AppContext as _, Context, Entity, Task, Window};
use olaria_core::{
    config::settings::OpenSource,
    editing::search,
    navigation::{Filter, Place, Query},
};

use super::{Open, Workspace};
use crate::{
    integrations::language::LanguageStatus,
    views::{
        go_to_all::{FileEntry, GoToAll as GoToAllView, GoToAllEvent, Scope, SymbolStatus},
        go_to_line::{GoToLine as GoToLineView, GoToLineEvent},
    },
};

/// Waits this long after a key before asking the C# server, so fast typing asks once.
const SYMBOL_DELAY: Duration = Duration::from_millis(120);

type SymbolsFuture =
    std::pin::Pin<Box<dyn Future<Output = anyhow::Result<Vec<olaria_core::navigation::Symbol>>>>>;

#[derive(Default)]
pub(super) struct GoToState {
    /// Where the cursor was when the box opened: Escape goes back there.
    origin: Option<Place>,
    /// The question to the C# server; a newer one replaces it, which cancels it.
    symbols: Option<Task<()>>,
    /// The file being compared, while the box chooses the other one (OLARIA-040).
    pub(super) compare: Option<PathBuf>,
}

impl Workspace {
    pub(super) fn show_go_to_all(
        &mut self,
        filter: Option<Filter>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let solution = editor.read(cx).solution();
        let (roots, root) = (search::roots(solution), solution.root.clone());
        let view = cx.new(|cx| GoToAllView::new(filter, root.clone(), window, cx));
        let subscription = cx.subscribe_in(&view, window, Self::on_go_to_all_event);
        self.go_to_all =
            Some(Open { view: view.clone(), _subscription: subscription, session_observer: None });
        self.go_to.origin = self.current_place(cx);
        self.go_to.compare = None;
        cx.notify();

        let entry = {
            let root = root.clone();
            move |path: PathBuf| FileEntry {
                label: path.strip_prefix(&root).unwrap_or(&path).display().to_string().into(),
                path,
            }
        };
        let recent: Vec<FileEntry> = self
            .navigation
            .history
            .recent_files()
            .filter(|path| path.starts_with(&root) && path.exists())
            .cloned()
            .map(&entry)
            .collect();
        view.update(cx, |view, cx| view.set_recent(recent, cx));
        let listing = cx.background_spawn(async move {
            let mut files: Vec<_> = search::list_files(&roots).into_iter().map(entry).collect();
            files.sort_by(|a, b| a.label.cmp(&b.label));
            files
        });
        cx.spawn({
            let view = view.clone();
            async move |_, cx| {
                let files = listing.await;
                view.update(cx, |view, cx| view.set_files(files, cx));
            }
        })
        .detach();
        let (query, scope) = view.read_with(cx, |view, cx| (view.query(cx), view.scope()));
        self.ask_symbols(&view, query, scope, cx);
    }

    /// Asks the C# server for the symbols of `query`, replacing the previous question.
    fn ask_symbols(
        &mut self,
        view: &Entity<GoToAllView>,
        query: Query,
        scope: Scope,
        cx: &mut Context<Self>,
    ) {
        self.go_to.symbols = None;
        let text = query.text.clone();
        let wants = query.filter.is_none_or(Filter::is_symbol);
        let language = self.language.as_ref().map(|(language, _)| language.clone());
        let status = language.as_ref().map(|language| language.read(cx).status().clone());
        let set = |status: SymbolStatus| {
            let text = text.clone();
            move |view: &mut GoToAllView, cx: &mut Context<GoToAllView>| {
                view.set_symbols(&text, Vec::new(), status, cx);
            }
        };
        match status {
            _ if !wants => return view.update(cx, set(SymbolStatus::Ready)),
            None | Some(LanguageStatus::Failed(_)) => {
                return view.update(cx, set(SymbolStatus::Unavailable));
            }
            Some(LanguageStatus::Installing | LanguageStatus::Loading) => {
                return view.update(cx, set(SymbolStatus::Loading));
            }
            Some(LanguageStatus::Ready) => {}
        }
        let Some(language) = language else { return };
        let active = self.current_place(cx).map(|place| place.path);
        let asking = match scope {
            Scope::CurrentDocument => {
                let Some(path) = active else { return view.update(cx, set(SymbolStatus::Ready)) };
                language.read(cx).document_symbols(&path).map(|future| Box::pin(future) as _)
            }
            // The server answers nothing useful for an empty text, and it is slow in big
            // solutions: with nothing typed, only files show.
            Scope::Solution if text.is_empty() => {
                return view.update(cx, set(SymbolStatus::Ready));
            }
            Scope::Solution => {
                language.read(cx).workspace_symbols(&text).map(|future| Box::pin(future) as _)
            }
        };
        let Some(asking): Option<SymbolsFuture> = asking else {
            return view.update(cx, set(SymbolStatus::Unavailable));
        };
        view.update(cx, |view, cx| view.set_symbols(&text, Vec::new(), SymbolStatus::Loading, cx));
        let view = view.downgrade();
        let timer = cx.background_executor().timer(SYMBOL_DELAY);
        self.go_to.symbols = Some(cx.spawn(async move |_, cx| {
            timer.await;
            let symbols = asking.await.unwrap_or_default();
            view.update(cx, |view, cx| view.set_symbols(&text, symbols, SymbolStatus::Ready, cx))
                .ok();
        }));
    }

    fn on_go_to_all_event(
        &mut self,
        view: &Entity<GoToAllView>,
        event: &GoToAllEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        match event {
            GoToAllEvent::Query(query, scope) => {
                return self.ask_symbols(view, query.clone(), *scope, cx);
            }
            GoToAllEvent::Preview(path, position) => {
                let preview = self.settings.tabs.previews(OpenSource::GoTo);
                let view = view.clone();
                let keep_focus: super::files::AfterOpen = Box::new(move |_, window, cx| {
                    view.update(cx, |view, cx| view.focus_query(window, cx));
                });
                let (path, position) = (path.clone(), *position);
                return self.open_file_as(
                    &editor,
                    path,
                    position,
                    preview,
                    Some(keep_focus),
                    window,
                    cx,
                );
            }
            GoToAllEvent::Go(..) | GoToAllEvent::Dismiss | GoToAllEvent::Browse => {}
        }
        self.go_to_all = None;
        self.go_to.symbols = None;
        let origin = self.go_to.origin.take();
        self.focus_handle.focus(window, cx);
        cx.notify();
        let active = editor.read(cx).active().cloned();
        if let Some(active) = &active {
            active.update(cx, |active, cx| active.focus(window, cx));
        }
        if let Some(left) = self.go_to.compare.take() {
            match event {
                GoToAllEvent::Go(Some(right), _) => {
                    self.compare_files(left, right.clone(), false, window, cx);
                }
                GoToAllEvent::Browse => self.browse_to_compare(left, window, cx),
                _ => {}
            }
            return;
        }
        match event {
            GoToAllEvent::Go(Some(path), position) => {
                let (line, column) = position.unwrap_or_default();
                self.record_navigation(origin, Place::new(path, line, column), cx);
                self.open_file(&editor, path.clone(), *position, window, cx);
            }
            GoToAllEvent::Go(None, Some(position)) => {
                if let Some(active) = active {
                    let path = active.read(cx).document().path().to_path_buf();
                    self.record_navigation(origin, Place::new(path, position.0, position.1), cx);
                    active.update(cx, |active, cx| active.go_to(*position, window, cx));
                }
            }
            // Back to where the cursor was before the arrows showed other files.
            GoToAllEvent::Dismiss => {
                if let Some(origin) = origin {
                    let position = Some((origin.line, origin.column));
                    self.navigation_return(origin.path, position, window, cx);
                }
            }
            GoToAllEvent::Go(None, None)
            | GoToAllEvent::Query(..)
            | GoToAllEvent::Preview(..)
            | GoToAllEvent::Browse => {}
        }
    }

    fn navigation_return(
        &mut self,
        path: PathBuf,
        position: Option<(u32, u32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let is_active = self.current_place(cx).is_some_and(|place| place.path == path);
        match is_active {
            true => {
                if let Some(active) = editor.read(cx).active().cloned()
                    && let Some(position) = position
                {
                    active.update(cx, |active, cx| active.go_to(position, window, cx));
                }
            }
            false => self.open_file(&editor, path, position, window, cx),
        }
    }

    pub(super) fn show_go_to_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = self.editor().and_then(|editor| editor.read(cx).active().cloned())
        else {
            return;
        };
        let (current, lines) = {
            let panel = active.read(cx);
            (panel.cursor(cx).0, panel.line_count(cx))
        };
        let view = cx.new(|cx| GoToLineView::new(current, lines, window, cx));
        let subscription = cx.subscribe_in(&view, window, Self::on_go_to_line_event);
        self.go_to_line = Some(Open { view, _subscription: subscription, session_observer: None });
        cx.notify();
    }

    fn on_go_to_line_event(
        &mut self,
        _: &Entity<GoToLineView>,
        event: &GoToLineEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_to_line = None;
        self.focus_handle.focus(window, cx);
        cx.notify();
        let Some(active) = self.editor().and_then(|editor| editor.read(cx).active().cloned())
        else {
            return;
        };
        if let GoToLineEvent::Go(line, column) = *event {
            let from = self.current_place(cx);
            let path = active.read(cx).document().path().to_path_buf();
            self.record_navigation(from, Place::new(path, line, column), cx);
            active.update(cx, |active, cx| active.go_to((line, column), window, cx));
        }
        active.update(cx, |active, cx| active.focus(window, cx));
    }
}
