//! "Soluções" panel: the tree of projects, folders and files.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        list::ListItem,
        tree::{TreeEvent, TreeItem, TreeState, tree},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::dotnet::solution::{DirEntry, Solution, SolutionItem, SolutionKind};

use crate::{
    assets::AppIcon,
    theme::{accents, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplorerEvent {
    /// The folder's contents must be read and passed to [`ExplorerPanel::set_dir`].
    LoadDir(PathBuf),
    OpenFile(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    Solution,
    SolutionFolder,
    Project,
    MissingProject,
    Folder,
    File,
    /// The folder could not be read.
    Error,
}

#[derive(Debug, Clone)]
struct Node {
    kind: NodeKind,
    /// File that a double click opens, or folder that expanding reads.
    path: PathBuf,
}

type Nodes = HashMap<SharedString, Node>;

pub struct ExplorerPanel {
    solution: Solution,
    dirs: HashMap<PathBuf, Result<Vec<DirEntry>, SharedString>>,
    expanded: HashSet<SharedString>,
    nodes: Rc<Nodes>,
    tree: Entity<TreeState>,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<ExplorerEvent> for ExplorerPanel {}
impl EventEmitter<PanelEvent> for ExplorerPanel {}

impl ExplorerPanel {
    pub fn new(solution: Solution, cx: &mut Context<Self>) -> Self {
        let tree = cx.new(|cx| TreeState::new(cx));
        let subscription = cx.subscribe(&tree, |this, _, event: &TreeEvent, cx| match event {
            TreeEvent::Expanded(id) => {
                this.expanded.insert(id.clone());
                this.load(id, cx);
            }
            TreeEvent::Collapsed(id) => {
                this.expanded.remove(id);
            }
        });
        let mut this = Self {
            solution,
            dirs: HashMap::new(),
            expanded: HashSet::new(),
            nodes: Rc::default(),
            tree,
            focus_handle: cx.focus_handle(),
            _subscription: subscription,
        };
        this.rebuild(cx);
        this.expand_initial(cx);
        this
    }

    /// Starts with the solution and its folders open, and the project too, if there is only one.
    fn expand_initial(&mut self, cx: &mut Context<Self>) {
        let single_project = self.solution.projects().len() == 1;
        let opens = |kind| match kind {
            NodeKind::Solution | NodeKind::SolutionFolder => true,
            NodeKind::Project => single_project,
            _ => false,
        };
        self.expanded =
            self.nodes.iter().filter(|(_, n)| opens(n.kind)).map(|(id, _)| id.clone()).collect();
        self.rebuild(cx);
        self.reload(cx);
    }

    /// Rereads the open folders, to reflect changes made outside Olaria.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        for id in &self.expanded {
            if let Some(path) = self.dir_of(id) {
                cx.emit(ExplorerEvent::LoadDir(path));
            }
        }
    }

    fn load(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        if let Some(path) = self.dir_of(id) {
            cx.emit(ExplorerEvent::LoadDir(path));
        }
    }

    fn dir_of(&self, id: &SharedString) -> Option<PathBuf> {
        let node = self.nodes.get(id)?;
        match node.kind {
            NodeKind::Folder => Some(node.path.clone()),
            NodeKind::Project => node.path.parent().map(Path::to_path_buf),
            NodeKind::Solution if self.solution.kind == SolutionKind::Folder => {
                Some(node.path.clone())
            }
            _ => None,
        }
    }

    pub fn set_dir(
        &mut self,
        path: PathBuf,
        entries: Result<Vec<DirEntry>, SharedString>,
        cx: &mut Context<Self>,
    ) {
        if self.dirs.get(&path) == Some(&entries) {
            return;
        }
        self.dirs.insert(path, entries);
        self.rebuild(cx);
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let mut builder =
            Builder { dirs: &self.dirs, expanded: &self.expanded, nodes: Nodes::default() };
        let solution = &self.solution;
        let label = match solution.kind {
            SolutionKind::Solution => format!("Solução {}", solution.name),
            SolutionKind::Project | SolutionKind::Folder => solution.name.clone(),
        };
        let root = match &solution.items[..] {
            // A standalone project is already the root; there is no solution to show above it.
            [item] if solution.kind == SolutionKind::Project => builder.solution_item("", item),
            items => {
                let id: SharedString = "solution".into();
                let children = match solution.kind {
                    SolutionKind::Folder => builder.dir(&id, &solution.path),
                    _ => items.iter().map(|item| builder.solution_item(&id, item)).collect(),
                };
                builder.item(id, label, NodeKind::Solution, &solution.path, children)
            }
        };
        self.nodes = Rc::new(builder.nodes);
        self.tree.update(cx, |tree, cx| {
            let selected = tree.selected_item().map(|item| item.id.clone());
            tree.set_items(vec![root], cx);
            let index = selected.and_then(|id| tree.index_of(&id));
            tree.set_selected_index(index, cx);
        });
        cx.notify();
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        let id = self.tree.read(cx).selected_item().map(|item| item.id.clone());
        if let Some(id) = id {
            self.open(&id, cx);
        }
    }

    fn open(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        if let Some(node) = self.nodes.get(id)
            && node.kind == NodeKind::File
        {
            cx.emit(ExplorerEvent::OpenFile(node.path.clone()));
        }
    }
}

/// Builds the tree items and the identifier index.
///
/// The identifier includes the parent's: the same folder can appear inside two projects.
struct Builder<'a> {
    dirs: &'a HashMap<PathBuf, Result<Vec<DirEntry>, SharedString>>,
    expanded: &'a HashSet<SharedString>,
    nodes: Nodes,
}

impl Builder<'_> {
    fn item(
        &mut self,
        id: SharedString,
        label: impl Into<SharedString>,
        kind: NodeKind,
        path: &Path,
        children: Vec<TreeItem>,
    ) -> TreeItem {
        self.nodes.insert(id.clone(), Node { kind, path: path.to_path_buf() });
        let is_folder =
            !matches!(kind, NodeKind::File | NodeKind::Error | NodeKind::MissingProject);
        TreeItem::new(id.clone(), label)
            .folder(is_folder)
            .expanded(self.expanded.contains(&id))
            .children(children)
    }

    fn solution_item(&mut self, parent: &str, item: &SolutionItem) -> TreeItem {
        match item {
            SolutionItem::Folder { name, items } => {
                let id = SharedString::from(format!("{parent}/pasta:{name}"));
                let children = items.iter().map(|item| self.solution_item(&id, item)).collect();
                self.item(id, name.clone(), NodeKind::SolutionFolder, Path::new(""), children)
            }
            SolutionItem::Project(project) => {
                let id = SharedString::from(format!("{parent}/projeto:{}", project.file.display()));
                if !project.exists {
                    let label = format!("{} (não encontrado)", project.name);
                    return self.item(id, label, NodeKind::MissingProject, &project.file, vec![]);
                }
                let children = self.dir(&id, project.dir());
                self.item(id, project.name.clone(), NodeKind::Project, &project.file, children)
            }
        }
    }

    /// Contents already read from a folder. Only descends into open folders, so link cycles stop.
    fn dir(&mut self, parent: &SharedString, path: &Path) -> Vec<TreeItem> {
        if !self.expanded.contains(parent) {
            return Vec::new();
        }
        let entries = match self.dirs.get(path) {
            None => return Vec::new(),
            Some(Ok(entries)) => entries,
            Some(Err(message)) => {
                let id = SharedString::from(format!("{parent}/erro"));
                return vec![self.item(id, message.clone(), NodeKind::Error, path, vec![])];
            }
        };
        entries
            .iter()
            .map(|entry| {
                let id = SharedString::from(format!("{parent}/{}", entry.name));
                let (kind, children) = match entry.is_dir {
                    true => (NodeKind::Folder, self.dir(&id, &entry.path)),
                    false => (NodeKind::File, Vec::new()),
                };
                self.item(id, entry.name.clone(), kind, &entry.path, children)
            })
            .collect()
    }
}

fn icon_for(node: &Node, cx: &App) -> (AppIcon, Hsla) {
    let colors = accents(cx);
    match node.kind {
        NodeKind::Solution => (AppIcon::Branches, colors.clay),
        NodeKind::SolutionFolder | NodeKind::Folder => (AppIcon::Folder, colors.amber),
        NodeKind::Project => (AppIcon::Project, colors.teal),
        NodeKind::MissingProject => (AppIcon::Warning, colors.amber),
        NodeKind::Error => (AppIcon::Error, cx.theme().danger),
        NodeKind::File => match node.path.extension().and_then(OsStr::to_str) {
            Some("cs") => (AppIcon::DocumentText, colors.teal),
            Some("csproj" | "props" | "targets") => (AppIcon::Project, colors.teal),
            Some("json") => (AppIcon::Braces, colors.olive),
            Some("sln" | "slnx") => (AppIcon::Branches, colors.clay),
            _ => (AppIcon::Document, cx.theme().muted_foreground),
        },
    }
}

impl BasePanel for ExplorerPanel {
    fn panel_name(&self) -> &'static str {
        "explorer"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for ExplorerPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Soluções"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }

    fn toolbar_buttons(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<Vec<Button>> {
        Some(vec![
            Button::new("reload")
                .ghost()
                .xsmall()
                .icon(Icon::new(AppIcon::Refresh))
                .tooltip("Atualizar")
                .accessibility_label("Atualizar a lista de arquivos")
                .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
        ])
    }
}

impl Focusable for ExplorerPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ExplorerPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nodes = self.nodes.clone();
        let this = cx.weak_entity();
        v_flex()
            .size_full()
            .py_1()
            .bg(cx.theme().popover)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "enter" {
                    this.open_selected(cx);
                }
            }))
            .child(tree(&self.tree, move |index, entry, selected, _, cx| {
                let id = entry.item().id.clone();
                let Some(node) = nodes.get(&id) else { return ListItem::new(index) };
                let (icon, color) = icon_for(node, cx);
                let arrow = match (entry.is_folder(), entry.is_expanded()) {
                    (false, _) => None,
                    (true, true) => Some(gpui_kit::component::IconName::ChevronDown),
                    (true, false) => Some(gpui_kit::component::IconName::ChevronRight),
                };
                let is_strong = matches!(node.kind, NodeKind::Solution | NodeKind::Project);
                let this = this.clone();
                ListItem::new(index)
                    .h(ui(26.))
                    .text_size(ui(13.))
                    .px_2()
                    .selected(selected)
                    .on_click(move |event, _, cx| {
                        if event.click_count() == 2 {
                            this.update(cx, |this, cx| this.open(&id, cx)).ok();
                        }
                    })
                    .child(
                        h_flex()
                            .gap_1p5()
                            .pl(ui(entry.depth() as f32 * 14.))
                            .child(
                                div()
                                    .flex_none()
                                    .w(ui(12.))
                                    .children(arrow.map(|arrow| Icon::new(arrow).xsmall())),
                            )
                            .child(Icon::new(icon).small().text_color(color))
                            .child(
                                div()
                                    .truncate()
                                    .when(is_strong, |label| label.font_semibold())
                                    .child(entry.item().label.clone()),
                            ),
                    )
            }))
    }
}
