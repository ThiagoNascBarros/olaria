//! Exibir › Exibição de Classes and Pesquisador de Objetos (OLARIA-048): reads the projects and
//! the libraries in the background and goes to what is chosen.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use gpui_kit::{AppContext as _, Context, Entity, InteractiveElement, Task, Window};
use olaria_core::{
    dotnet::{metadata, templates::discovery::dotnet_root},
    language::{
        api_tree::{Content, Group},
        class_view::{self, Cache},
    },
};

use super::{Workspace, notify_error};
use crate::{
    actions::{ShowClassView, ShowObjectBrowser},
    views::editor::{ApiBrowser, ApiEvent, ApiScope, ApiView, EditorView, LibrarySymbol},
};

/// What was read, so that a save only reads the file that changed.
#[derive(Default)]
pub(super) struct ApiState {
    cache: Cache,
    /// A newer reading replaces it.
    reading: Option<Task<()>>,
}

const BATCH: Duration = Duration::from_millis(200);

const VIEWS: [ApiView; 2] = [ApiView::Classes, ApiView::Objects];

impl Workspace {
    pub(super) fn api_actions<E: InteractiveElement>(root: E, cx: &mut Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &ShowClassView, window, cx| {
            this.show_api_view(ApiView::Classes, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ShowObjectBrowser, window, cx| {
            this.show_api_view(ApiView::Objects, window, cx);
        }))
    }

    fn show_api_view(&mut self, view: ApiView, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        editor.update(cx, |editor, cx| editor.show_api_view(view, window, cx));
        self.refresh_apis(cx);
    }

    /// Reads again what changed, if one of the views exists. Called after each save too.
    pub(super) fn refresh_apis(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let views = VIEWS.map(|view| editor.read(cx).api_view(view).cloned());
        if views.iter().flatten().next().is_none() {
            return;
        }
        let everything =
            views.iter().flatten().any(|it| it.read(cx).scope() == ApiScope::Everything);
        let solution = editor.read(cx).solution();
        let projects = solution.projects().into_iter();
        let projects: Vec<_> = projects
            .filter(|project| project.exists && solution.is_loaded(&project.file))
            .map(|project| (project.name.clone(), project.file.clone()))
            .collect();
        let root = dotnet_root(self.dotnet.program()).filter(|_| everything);
        let mut cache = self.apis.cache.clone();
        let reading = cx.background_spawn(async move {
            let groups = groups(&mut cache, &projects);
            let libraries = match everything {
                true => libraries(&projects, root.as_deref()),
                false => Vec::new(),
            };
            (cache, groups, libraries)
        });
        self.apis.reading = Some(cx.spawn(async move |this, cx| {
            let (cache, projects, libraries) = reading.await;
            this.update(cx, |this, cx| {
                this.apis.cache = cache;
                for view in views.into_iter().flatten() {
                    view.update(cx, |view, cx| {
                        let mut groups = projects.clone();
                        if view.scope() == ApiScope::Everything {
                            groups.extend(libraries.iter().cloned());
                        }
                        view.set_groups(groups, cx);
                    });
                }
            })
            .ok();
        }));
    }

    pub(super) fn on_api_event(
        &mut self,
        editor: &Entity<EditorView>,
        view: &Entity<ApiBrowser>,
        event: &ApiEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ApiEvent::Read(libraries) => Self::read_libraries(view, libraries.clone(), cx),
            ApiEvent::ScopeChanged => self.refresh_apis(cx),
            ApiEvent::Open(place) => {
                self.open_file(editor, place.path.clone(), Some(place.position), window, cx);
            }
            ApiEvent::OpenLibrary(symbol) => self.open_library_symbol(symbol.clone(), window, cx),
            // The editor closes it.
            ApiEvent::CloseRequested => {}
        }
    }

    /// Shows what was read every now and then, not at each one: a search goes through all of it.
    fn read_libraries(view: &Entity<ApiBrowser>, libraries: Vec<PathBuf>, cx: &mut Context<Self>) {
        let view = view.downgrade();
        let mut waiting = libraries.into_iter();
        cx.spawn(async move |_, cx| {
            loop {
                let reading = cx.background_spawn(async move {
                    let started = Instant::now();
                    let mut read = Vec::new();
                    while started.elapsed() < BATCH
                        && let Some(library) = waiting.next()
                    {
                        let types = metadata::read(&library).map_err(|error| error.to_string());
                        read.push((library, types));
                    }
                    (read, waiting)
                });
                let (read, rest) = reading.await;
                waiting = rest;
                if read.is_empty() || view.update(cx, |it, cx| it.set_libraries(read, cx)).is_err()
                {
                    return;
                }
            }
        })
        .detach();
    }

    fn open_library_symbol(
        &mut self,
        symbol: LibrarySymbol,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let asking = self.language.as_ref().and_then(|(language, _)| {
            language.read(cx).library_type(&symbol.project, &symbol.type_name, cx)
        });
        let Some(asking) = asking else {
            return editor
                .update(cx, |editor, cx| editor.set_note("O C# ainda não está pronto.", cx));
        };
        cx.spawn_in(window, async move |this, cx| {
            let place = match asking.await {
                Ok(Some(target)) => {
                    let reading = cx.background_spawn(async move {
                        let place = member_place(&target.path, &symbol);
                        (target.path, place.unwrap_or(target.range.start))
                    });
                    Some(reading.await)
                }
                Ok(None) => None,
                Err(error) => {
                    cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
                    return;
                }
            };
            this.update_in(cx, |this, window, cx| match place {
                Some((path, at)) => this.open_file(&editor, path, Some(at), window, cx),
                None => editor.update(cx, |it, cx| it.set_note("Fonte não disponível.", cx)),
            })
            .ok();
        })
        .detach();
    }
}

fn groups(cache: &mut Cache, projects: &[(String, PathBuf)]) -> Vec<Group> {
    let folders: Vec<PathBuf> =
        projects.iter().filter_map(|(_, file)| Some(file.parent()?.to_path_buf())).collect();
    let project = |(name, file): &(String, PathBuf)| {
        let types = file.parent().map(|dir| cache.project(dir, &folders)).unwrap_or_default();
        Group {
            name: name.clone(),
            library: None,
            project: file.clone(),
            content: Content::Types(types),
        }
    };
    projects.iter().map(project).collect()
}

/// Of all the projects, each once.
fn libraries(projects: &[(String, PathBuf)], root: Option<&std::path::Path>) -> Vec<Group> {
    let mut found: Vec<Group> = Vec::new();
    for (_, project) in projects {
        for library in metadata::libraries::of_project(project, root) {
            let name = metadata::libraries::name(&library);
            if found.iter().any(|it| it.name == name) {
                continue;
            }
            let (project, library) = (project.clone(), Some(library));
            found.push(Group { name, library, project, content: Content::Unread });
        }
    }
    found.sort_by_cached_key(|it| it.name.to_lowercase());
    found
}

/// Where the member is in the file that the server wrote for its type.
fn member_place(path: &std::path::Path, symbol: &LibrarySymbol) -> Option<(u32, u32)> {
    let wanted = symbol.member.as_ref()?;
    let source = std::fs::read_to_string(path).ok()?;
    let types = class_view::types_of(&source, path);
    let members = &types.iter().find(|it| it.full_name() == symbol.type_name)?.members;
    // The label may differ in what only the source says, such as `string?`.
    let plain = |label: &str| label.replace('?', "");
    let found = members
        .iter()
        .find(|it| plain(&it.label) == plain(&wanted.label))
        .or_else(|| members.iter().find(|it| it.name == wanted.name))?;
    Some(found.place.as_ref()?.position)
}
