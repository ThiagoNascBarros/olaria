//! Search, filters and scope of the "Soluções" tree, and the toolbar above it, as in Visual
//! Studio's Solution Explorer.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::{
    dotnet::solution::DirEntry,
    editing::tree_filter::{FilterResult, Hit},
};

use super::{ExplorerEvent, ExplorerPanel, NodeKind};
use crate::{assets::AppIcon, theme::ui};

/// The tree shows only one of these sets at a time, as in Visual Studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Only {
    /// Files with changes in Git, untracked ones included.
    Pending,
    /// Files with an open tab.
    Open,
}

/// What the workspace computes in the background for the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterRequest {
    pub text: String,
    /// Also look inside the files.
    pub in_contents: bool,
    pub only: Option<std::collections::HashSet<PathBuf>>,
    /// The folder "Escopo para este" chose.
    pub scope: Option<PathBuf>,
}

/// The node the tree starts from, after "Escopo para este".
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Scope {
    pub id: SharedString,
    /// Folder the search is limited to.
    pub dir: PathBuf,
}

/// The filter's answer, in the shape the tree is built from.
#[derive(Debug, Default)]
pub(super) struct Shown {
    /// What each folder shows: only hits and the folders above them.
    pub dirs: HashMap<PathBuf, Vec<DirEntry>>,
    pub hits: HashMap<PathBuf, Hit>,
    pub truncated: bool,
}

impl Shown {
    pub fn new(result: FilterResult) -> Self {
        let mut dirs: HashMap<PathBuf, Vec<DirEntry>> = HashMap::new();
        let paths = result.hits.keys().chain(&result.ancestors);
        for path in paths {
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else { continue };
            let is_dir = result.ancestors.contains(path)
                || result.hits.get(path).is_some_and(|hit| hit.is_dir);
            let entry = DirEntry {
                name: name.to_string_lossy().into_owned(),
                path: path.clone(),
                is_dir,
                hidden: false,
            };
            dirs.entry(parent.to_path_buf()).or_default().push(entry);
        }
        for ancestor in &result.ancestors {
            dirs.entry(ancestor.clone()).or_default();
        }
        for entries in dirs.values_mut() {
            entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase(), e.name.clone()));
            entries.dedup_by(|a, b| a.path == b.path);
        }
        Self { dirs, hits: result.hits, truncated: result.truncated }
    }

    pub fn is_empty(&self) -> bool {
        self.hits.is_empty()
    }
}

/// State of the search, the filters and the scope.
pub(super) struct Filtering {
    pub search: Entity<InputState>,
    pub in_contents: bool,
    pub only: Option<Only>,
    /// Files with changes in Git. `None`: the solution is not in a repository.
    pub pending: Option<HashSet<PathBuf>>,
    pub open: HashSet<PathBuf>,
    /// The result being shown. `None`: the normal tree.
    pub shown: Option<Shown>,
    /// Nodes closed by hand in the filtered tree. The normal tree's open nodes stay as they were.
    pub collapsed: HashSet<SharedString>,
    pub show_all: bool,
    pub scope: Option<Scope>,
    pub back: Vec<Option<Scope>>,
    pub forward: Vec<Option<Scope>>,
}

impl Filtering {
    pub fn new(search: Entity<InputState>) -> Self {
        Self {
            search,
            in_contents: false,
            only: None,
            pending: None,
            open: HashSet::new(),
            shown: None,
            collapsed: HashSet::new(),
            show_all: false,
            scope: None,
            back: Vec::new(),
            forward: Vec::new(),
        }
    }
}

impl ExplorerPanel {
    /// What to compute, or `None` when the tree is not narrowed.
    pub fn filter_request(&self, cx: &gpui_kit::App) -> Option<FilterRequest> {
        let filtering = &self.filtering;
        let text = filtering.search.read(cx).value().trim().to_string();
        let only = filtering.only.map(|only| match only {
            Only::Pending => filtering.pending.clone().unwrap_or_default(),
            Only::Open => filtering.open.clone(),
        });
        if text.is_empty() && only.is_none() {
            return None;
        }
        let scope = filtering.scope.as_ref().map(|scope| scope.dir.clone());
        Some(FilterRequest { text, in_contents: filtering.in_contents, only, scope })
    }

    /// Asks for the filter again, after the text, an option or a set changed.
    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        let request = self.filter_request(cx);
        if request.is_none() && self.filtering.shown.is_some() {
            // What was selected in the results stays selected, as in Visual Studio.
            let selected = self.selected_id(cx).and_then(|id| self.nodes.get(&id));
            let selected = selected.map(|node| node.path.clone());
            self.filtering.shown = None;
            self.filtering.collapsed.clear();
            self.rebuild(cx);
            if let Some(path) = selected {
                self.reveal(path, cx);
            }
        }
        cx.emit(ExplorerEvent::Filter(request));
        cx.notify();
    }

    /// The answer to the last [`ExplorerEvent::Filter`].
    pub fn set_result(&mut self, result: FilterResult, cx: &mut Context<Self>) {
        if self.filter_request(cx).is_none() {
            return;
        }
        self.filtering.shown = Some(Shown::new(result));
        self.rebuild(cx);
    }

    pub fn is_filtering(&self) -> bool {
        self.filtering.shown.is_some()
    }

    /// The files with changes in Git, for the "Alterações pendentes" filter.
    pub fn set_pending(&mut self, pending: Option<HashSet<PathBuf>>, cx: &mut Context<Self>) {
        if self.filtering.pending != pending {
            self.filtering.pending = pending;
            if self.filtering.pending.is_none() && self.filtering.only == Some(Only::Pending) {
                self.filtering.only = None;
            }
            if self.filtering.only == Some(Only::Pending) || self.filtering.pending.is_none() {
                self.refilter(cx);
            }
            cx.notify();
        }
    }

    /// The files with a tab, for the "Arquivos abertos" filter.
    pub fn set_open(&mut self, open: HashSet<PathBuf>, cx: &mut Context<Self>) {
        if self.filtering.open != open {
            self.filtering.open = open;
            if self.filtering.only == Some(Only::Open) {
                self.refilter(cx);
            }
        }
    }

    pub fn only(&self) -> Option<Only> {
        self.filtering.only
    }

    /// Turns a filter on, or off if it was the one on.
    pub fn toggle_only(&mut self, only: Only, cx: &mut Context<Self>) {
        if only == Only::Pending && self.filtering.pending.is_none() {
            return;
        }
        self.filtering.only = match self.filtering.only == Some(only) {
            true => None,
            false => Some(only),
        };
        self.refilter(cx);
    }

    pub fn show_all(&self) -> bool {
        self.filtering.show_all
    }

    /// Shows, or hides again, what the projects leave out, reading the open folders again.
    pub fn set_show_all(&mut self, show_all: bool, cx: &mut Context<Self>) {
        if self.filtering.show_all != show_all {
            self.filtering.show_all = show_all;
            self.reload(cx);
            cx.notify();
        }
    }

    fn toggle_show_all(&mut self, cx: &mut Context<Self>) {
        let show_all = !self.filtering.show_all;
        self.set_show_all(show_all, cx);
        cx.emit(ExplorerEvent::ShowAll(show_all));
    }

    /// Closes everything but the solution, its folders and the projects.
    pub fn collapse_all(&mut self, cx: &mut Context<Self>) {
        let stays = |kind| {
            matches!(kind, NodeKind::Solution | NodeKind::SolutionFolder | NodeKind::Project)
        };
        let scope = self.filtering.scope.as_ref().map(|scope| scope.id.clone());
        let closes = |id: &SharedString, kind| !stays(kind) && Some(id) != scope.as_ref();
        match self.filtering.shown.is_some() {
            true => {
                let closed = self.nodes.iter().filter(|(id, node)| closes(id, node.kind));
                self.filtering.collapsed = closed.map(|(id, _)| id.clone()).collect();
            }
            false => {
                let nodes = self.nodes.clone();
                self.expanded.retain(|id| nodes.get(id).is_some_and(|node| !closes(id, node.kind)));
            }
        }
        self.rebuild(cx);
    }

    /// "Escopo para este": the tree starts from this project or folder.
    pub(super) fn scope_to(&mut self, id: SharedString, cx: &mut Context<Self>) {
        let Some(dir) = self.dir_of(&id) else { return };
        let scope = Some(Scope { id: id.clone(), dir });
        if self.filtering.scope == scope {
            return;
        }
        let previous = std::mem::replace(&mut self.filtering.scope, scope);
        self.filtering.back.push(previous);
        self.filtering.forward.clear();
        self.expanded.insert(id.clone());
        self.load(&id, cx);
        self.scope_changed(cx);
    }

    pub fn scope_back(&mut self, cx: &mut Context<Self>) {
        if let Some(scope) = self.filtering.back.pop() {
            let current = std::mem::replace(&mut self.filtering.scope, scope);
            self.filtering.forward.push(current);
            self.scope_changed(cx);
        }
    }

    pub fn scope_forward(&mut self, cx: &mut Context<Self>) {
        if let Some(scope) = self.filtering.forward.pop() {
            let current = std::mem::replace(&mut self.filtering.scope, scope);
            self.filtering.back.push(current);
            self.scope_changed(cx);
        }
    }

    pub fn scope_home(&mut self, cx: &mut Context<Self>) {
        if self.filtering.scope.is_some() {
            let current = self.filtering.scope.take();
            self.filtering.back.push(current);
            self.filtering.forward.clear();
            self.scope_changed(cx);
        }
    }

    /// The folder the tree starts from, if it is scoped.
    pub fn scope(&self) -> Option<&std::path::Path> {
        self.filtering.scope.as_ref().map(|scope| scope.dir.as_path())
    }

    fn scope_changed(&mut self, cx: &mut Context<Self>) {
        self.rebuild(cx);
        if self.filter_request(cx).is_some() {
            self.refilter(cx);
        }
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filtering.search.update(cx, |search, cx| search.focus(window, cx));
    }

    /// From the search box to the tree, keeping the selection or taking the first item.
    fn focus_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tree.update(cx, |tree, cx| {
            if tree.selected_index().is_none() {
                tree.set_selected_index(Some(0), cx);
            }
            tree.focus(window, cx);
        });
    }

    /// `↓` goes down to the tree; `Esc` in an empty box gives the focus back to the editor.
    fn search_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.modified() {
            return;
        }
        match keystroke.key.as_str() {
            "down" => {
                self.focus_tree(window, cx);
                cx.stop_propagation();
            }
            "escape" if self.filtering.search.read(cx).value().is_empty() => {
                cx.emit(ExplorerEvent::ReturnFocus);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let filtering = &self.filtering;
        let gray = cx.theme().muted_foreground;
        let tool = |id: &'static str, icon: AppIcon, label: &'static str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(icon).text_color(gray))
                .tooltip(label)
                .accessibility_label(label)
        };
        let has_git = filtering.pending.is_some();
        let only = filtering.only;
        let this = cx.entity();
        let options = this.clone();
        let searching = !filtering.search.read(cx).value().is_empty();
        let in_contents = filtering.in_contents;
        v_flex()
            .flex_none()
            .gap_1()
            .px_1()
            .pb_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_0p5()
                    .child(
                        tool("scope-back", AppIcon::ArrowLeft, "Voltar")
                            .disabled(filtering.back.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.scope_back(cx))),
                    )
                    .child(
                        tool("scope-forward", AppIcon::ArrowRight, "Avançar")
                            .disabled(filtering.forward.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.scope_forward(cx))),
                    )
                    .child(
                        tool("scope-home", AppIcon::Home, "Início")
                            .disabled(filtering.scope.is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.scope_home(cx))),
                    )
                    .child(separator(cx))
                    .child(
                        tool("sync-active", AppIcon::Sync, "Sincronizar com o documento ativo")
                            .tooltip("Sincronizar com o documento ativo (Ctrl+[, S)")
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(ExplorerEvent::SyncActive)),
                            ),
                    )
                    .child(
                        Button::new("only-filter")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(AppIcon::Filter).text_color(match only {
                                Some(_) => cx.theme().primary,
                                None => gray,
                            }))
                            .selected(only.is_some())
                            .tooltip("Filtros")
                            .accessibility_label("Filtros")
                            .dropdown_menu(move |menu, _, _| {
                                let pending = this.clone();
                                let open = this.clone();
                                let menu = menu
                                    .item(
                                        PopupMenuItem::new("Alterações pendentes (Ctrl+[, P)")
                                            .checked(only == Some(Only::Pending))
                                            .disabled(!has_git)
                                            .on_click(move |_, _, cx| {
                                                pending.update(cx, |this, cx| {
                                                    this.toggle_only(Only::Pending, cx);
                                                });
                                            }),
                                    )
                                    .item(
                                        PopupMenuItem::new("Arquivos abertos (Ctrl+[, O)")
                                            .checked(only == Some(Only::Open))
                                            .on_click(move |_, _, cx| {
                                                open.update(cx, |this, cx| {
                                                    this.toggle_only(Only::Open, cx);
                                                });
                                            }),
                                    );
                                match has_git {
                                    true => menu,
                                    false => menu.item(
                                        PopupMenuItem::new(
                                            "A solução não está num repositório Git",
                                        )
                                        .disabled(true),
                                    ),
                                }
                            }),
                    )
                    .child(
                        tool("collapse-all", AppIcon::CollapseAll, "Recolher tudo")
                            .on_click(cx.listener(|this, _, _, cx| this.collapse_all(cx))),
                    )
                    .child(
                        tool("show-all", AppIcon::ShowAll, "Mostrar todos os arquivos")
                            .selected(filtering.show_all)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_show_all(cx))),
                    ),
            )
            .child(
                div()
                    .capture_key_down(cx.listener(|this, event, window, cx| {
                        this.search_key(event, window, cx);
                    }))
                    .child(
                        Input::new(&filtering.search)
                            .id("explorer-search")
                            .small()
                            .aria_label("Pesquisar no Gerenciador de Soluções")
                            .prefix(Icon::new(IconName::Search).small())
                            .when(searching, |input| input.cleanable(true))
                            .suffix(
                                Button::new("search-options")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::ChevronDown).size(ui(12.)))
                                    .accessibility_label("Opções de pesquisa")
                                    .dropdown_menu(move |menu, _, _| {
                                        let this = options.clone();
                                        menu.item(
                                            PopupMenuItem::new(
                                                "Pesquisar dentro do conteúdo dos arquivos",
                                            )
                                            .checked(in_contents)
                                            .on_click(
                                                move |_, _, cx| {
                                                    this.update(cx, |this, cx| {
                                                        this.filtering.in_contents = !in_contents;
                                                        this.refilter(cx);
                                                    });
                                                },
                                            ),
                                        )
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// The line under the filtered tree, when there is nothing or too much.
    pub(super) fn render_filter_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = self.filtering.shown.as_ref()?;
        let text = match (shown.is_empty(), shown.truncated) {
            (true, _) => "Nenhum resultado.",
            (false, true) => "Refine a busca para ver mais.",
            (false, false) => return None,
        };
        Some(
            div()
                .id("explorer-filter-note")
                .aria_label(text)
                .test_support()
                .flex_none()
                .px_3()
                .py_2()
                .text_size(ui(12.))
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element(),
        )
    }
}

fn separator(cx: &gpui_kit::App) -> impl IntoElement {
    div().mx_0p5().w(gpui_kit::px(1.)).h(ui(14.)).bg(cx.theme().border)
}
