//! "Soluções" panel: the tree of projects, folders and files.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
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
use olaria_core::{
    dotnet::solution::{DirEntry, Solution, SolutionItem, SolutionKind},
    files::remap,
};

mod menu;
mod naming;

pub use naming::{NamePlace, NameRequest, OnName};

use menu::{fill_menu, offers};
use naming::{Naming, pending_id};

use super::context_menu::{
    ExplorerCommand, MenuContext, MenuItem, Ready, Target, TargetKind, menu_for,
};
use crate::{
    actions::{
        ExplorerCancelCut, ExplorerCopy, ExplorerCut, ExplorerDelete, ExplorerNewItem,
        ExplorerOpen, ExplorerPaste, ExplorerRename,
    },
    assets::AppIcon,
    theme::{accents, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplorerEvent {
    /// The folder's contents must be read and passed to [`ExplorerPanel::set_dir`].
    LoadDir(PathBuf),
    OpenFile(PathBuf),
    /// A single click on a file: Visual Studio shows it in the preview tab.
    Preview(PathBuf),
    /// A command chosen in the right-click menu or by its shortcut.
    Command(ExplorerCommand, Target),
}

/// The tree's own clipboard: a file or folder kept by "Copiar" or "Recortar".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clip {
    Copy(PathBuf),
    Cut(PathBuf),
}

impl Clip {
    pub fn path(&self) -> &Path {
        match self {
            Self::Copy(path) | Self::Cut(path) => path,
        }
    }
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
    /// A new folder whose name is being typed.
    Pending,
}

#[derive(Debug, Clone)]
struct Node {
    kind: NodeKind,
    /// File that a double click opens, or folder that expanding reads.
    path: PathBuf,
    /// `.csproj` of the project that holds the node, the project itself included.
    project: Option<PathBuf>,
}

type Nodes = HashMap<SharedString, Node>;

pub struct ExplorerPanel {
    solution: Solution,
    dirs: HashMap<PathBuf, Result<Vec<DirEntry>, SharedString>>,
    expanded: HashSet<SharedString>,
    /// Folders that were open before a rename or move, by their new paths: they open again when
    /// the tree shows them.
    reopen: HashSet<PathBuf>,
    nodes: Rc<Nodes>,
    tree: Entity<TreeState>,
    /// Commands that already work, the only ones the menu and the shortcuts offer.
    ready: Ready,
    /// Item to select as soon as its folder is read.
    revealing: Option<PathBuf>,
    /// Name being typed in the tree.
    naming: Option<Naming>,
    /// What "Copiar" or "Recortar" kept for "Colar".
    clipboard: Option<Clip>,
    /// A build or a program is running.
    busy: bool,
    /// The project Start runs, shown in bold, and the projects that can run.
    startup: Option<PathBuf>,
    runnable: Vec<PathBuf>,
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
            reopen: HashSet::new(),
            nodes: Rc::default(),
            tree,
            ready: Ready::default(),
            revealing: None,
            naming: None,
            clipboard: None,
            busy: false,
            startup: None,
            runnable: Vec::new(),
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
        if self.dirs.get(&path) != Some(&entries) {
            self.dirs.insert(path, entries);
            self.rebuild(cx);
        }
        self.reveal_step(cx);
    }

    /// Opens the folders down to `path` and selects it as soon as it shows up in the tree.
    pub fn reveal(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.revealing = Some(path);
        self.reveal_step(cx);
    }

    fn reveal_step(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.revealing.clone() else { return };
        let found =
            self.nodes.iter().find(|(_, node)| node.path == target && node.kind != NodeKind::Error);
        if let Some((id, _)) = found {
            let id = id.clone();
            let selected = self.tree.update(cx, |tree, cx| {
                let index = tree.index_of(&id);
                tree.set_selected_index(index, cx);
                index.is_some()
            });
            if selected {
                self.revealing = None;
                cx.notify();
                return;
            }
        }
        let closed: Vec<SharedString> = self
            .nodes
            .keys()
            .filter(|id| !self.expanded.contains(*id))
            .filter(|id| {
                self.holder_of(id).is_some_and(|dir| target.starts_with(&dir) && dir != target)
            })
            .cloned()
            .collect();
        if closed.is_empty() {
            return;
        }
        self.expanded.extend(closed.iter().cloned());
        self.rebuild(cx);
        for id in &closed {
            self.load(id, cx);
        }
        // Solution folders need no reading: their children are already in the tree.
        self.reveal_step(cx);
    }

    /// What a node holds: its folder on disk, or the names of a solution folder.
    fn holder_of(&self, id: &SharedString) -> Option<PathBuf> {
        match self.nodes.get(id)?.kind {
            NodeKind::SolutionFolder => self.nodes.get(id).map(|node| node.path.clone()),
            _ => self.dir_of(id),
        }
    }

    /// After a rename or move on disk: the open folders under `from`, or `from` itself, stay open
    /// at the same place in `to`.
    pub fn remap_expanded(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let affected: Vec<(SharedString, PathBuf)> = self
            .expanded
            .iter()
            .filter_map(|id| Some((id.clone(), self.nodes.get(id)?.path.clone())))
            .filter(|(_, path)| remap(path, from, to).is_some())
            .collect();
        for (id, path) in affected {
            self.expanded.remove(&id);
            self.reopen.insert(remap(&path, from, to).unwrap_or(path));
        }
        cx.notify();
    }

    /// Shows the solution read again, keeping the open nodes open.
    pub fn set_solution(&mut self, solution: Solution, cx: &mut Context<Self>) {
        self.solution = solution;
        self.rebuild(cx);
        self.reveal_step(cx);
    }

    /// Reads one folder again, if the tree shows it.
    pub fn reload_dir(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.dirs.contains_key(path) {
            cx.emit(ExplorerEvent::LoadDir(path.to_path_buf()));
        }
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let mut builder = Builder {
            dirs: &self.dirs,
            expanded: &self.expanded,
            nodes: Nodes::default(),
            project: None,
            folder: PathBuf::new(),
            pending: self
                .naming
                .as_ref()
                .filter(|naming| naming.place == NamePlace::NewChild)
                .map(|naming| naming.id.clone()),
        };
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
        let reopened: Vec<SharedString> = self
            .nodes
            .iter()
            .filter(|(_, node)| self.reopen.remove(&node.path))
            .map(|(id, _)| id.clone())
            .collect();
        if !reopened.is_empty() {
            // Built again, so the reopened folders show their children as soon as they are read.
            self.expanded.extend(reopened.iter().cloned());
            for id in &reopened {
                self.load(id, cx);
            }
            return self.rebuild(cx);
        }
        // While a name is typed, its node is the selected one, as in Visual Studio.
        let naming = self.naming_node();
        self.tree.update(cx, |tree, cx| {
            let selected = naming.or_else(|| tree.selected_item().map(|item| item.id.clone()));
            tree.set_items(vec![root], cx);
            let index = selected.and_then(|id| tree.index_of(&id));
            tree.set_selected_index(index, cx);
        });
        cx.notify();
    }

    /// The startup project, in bold, and the projects "Definir como projeto de inicialização"
    /// is offered on.
    pub fn set_startup(
        &mut self,
        startup: Option<PathBuf>,
        runnable: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.startup != startup || self.runnable != runnable {
            self.startup = startup;
            self.runnable = runnable;
            // The rows are drawn by the tree: it has to be told.
            self.tree.update(cx, |_, cx| cx.notify());
            cx.notify();
        }
    }

    /// The project shown in bold, for tests.
    pub fn startup(&self) -> Option<&Path> {
        self.startup.as_deref()
    }

    pub fn set_busy(&mut self, busy: bool) {
        self.busy = busy;
    }

    pub fn clipboard(&self) -> Option<&Clip> {
        self.clipboard.as_ref()
    }

    pub fn set_clipboard(&mut self, clip: Clip, cx: &mut Context<Self>) {
        self.clipboard = Some(clip);
        cx.notify();
    }

    pub fn clear_clipboard(&mut self, cx: &mut Context<Self>) {
        self.clipboard = None;
        cx.notify();
    }

    pub fn set_ready(&mut self, ready: Ready, cx: &mut Context<Self>) {
        self.ready = ready;
        cx.notify();
    }

    /// Name of the selected node, as the tree shows it.
    pub fn selected_label(&self, cx: &App) -> Option<String> {
        self.tree.read(cx).selected_item().map(|item| item.label.to_string())
    }

    fn selected_id(&self, cx: &App) -> Option<SharedString> {
        self.tree.read(cx).selected_item().map(|item| item.id.clone())
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_id(cx) {
            self.open(&id, true, cx);
        }
    }

    /// What a menu command acts on, for the node `id`.
    fn target_of(&self, id: &SharedString) -> Option<Target> {
        let node = self.nodes.get(id)?;
        let kind = match node.kind {
            NodeKind::Solution => TargetKind::Solution,
            NodeKind::SolutionFolder => TargetKind::SolutionFolder,
            NodeKind::Project => TargetKind::Project,
            NodeKind::MissingProject => TargetKind::MissingProject,
            NodeKind::Folder => TargetKind::Folder,
            NodeKind::File => TargetKind::File,
            NodeKind::Error | NodeKind::Pending => return None,
        };
        Some(Target { kind, path: node.path.clone(), project: node.project.clone() })
    }

    fn menu_context(&self, target: &Target) -> MenuContext {
        MenuContext {
            ready: self.ready,
            // Something kept that is still there.
            has_clipboard: self.clipboard.is_some(),
            solution_kind: self.solution.kind,
            is_startup: self.startup.as_ref() == Some(&target.path),
            is_runnable: self.runnable.contains(&target.path),
            is_busy: self.busy,
        }
    }

    /// Selects the node and gives its menu, as a right click does.
    fn menu_at(&mut self, index: usize, cx: &mut Context<Self>) -> Option<(Target, Vec<MenuItem>)> {
        let id = self.tree.read(cx).entry(index)?.item().id.clone();
        self.tree.update(cx, |tree, cx| tree.set_selected_index(Some(index), cx));
        let target = self.target_of(&id)?;
        let items = menu_for(&target, &self.menu_context(&target));
        Some((target, items))
    }

    /// Runs a command on the selected node, if it is ready and its menu offers it.
    fn run_on_selected(&mut self, command: ExplorerCommand, cx: &mut Context<Self>) {
        let Some(target) = self.selected_id(cx).and_then(|id| self.target_of(&id)) else {
            return;
        };
        if offers(&menu_for(&target, &self.menu_context(&target)), command) {
            self.run(command, target, cx);
        }
    }

    fn run(&mut self, command: ExplorerCommand, target: Target, cx: &mut Context<Self>) {
        cx.emit(ExplorerEvent::Command(command, target));
    }

    fn open(&mut self, id: &SharedString, permanent: bool, cx: &mut Context<Self>) {
        if let Some(node) = self.nodes.get(id)
            && node.kind == NodeKind::File
        {
            let path = node.path.clone();
            cx.emit(match permanent {
                true => ExplorerEvent::OpenFile(path),
                false => ExplorerEvent::Preview(path),
            });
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
    /// Project being built, for the nodes inside it.
    project: Option<PathBuf>,
    /// Solution folder being built, as the relative path of its names.
    folder: PathBuf,
    /// Node that shows a new child with a field for its name, first among its children.
    pending: Option<SharedString>,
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
        let project = match kind {
            NodeKind::Project | NodeKind::MissingProject => Some(path.to_path_buf()),
            _ => self.project.clone(),
        };
        let mut children = children;
        if self.pending.as_ref() == Some(&id) {
            let pending = pending_id(&id);
            let node = Node { kind: NodeKind::Pending, path: PathBuf::new(), project: None };
            self.nodes.insert(pending.clone(), node);
            children.insert(0, TreeItem::new(pending, ""));
        }
        self.nodes.insert(id.clone(), Node { kind, path: path.to_path_buf(), project });
        let is_folder = !matches!(
            kind,
            NodeKind::File | NodeKind::Error | NodeKind::MissingProject | NodeKind::Pending
        );
        TreeItem::new(id.clone(), label)
            .folder(is_folder)
            .expanded(self.expanded.contains(&id))
            .children(children)
    }

    fn solution_item(&mut self, parent: &str, item: &SolutionItem) -> TreeItem {
        match item {
            SolutionItem::Folder { name, items } => {
                let id = SharedString::from(format!("{parent}/pasta:{name}"));
                let path = self.folder.join(name);
                let outer = std::mem::replace(&mut self.folder, path.clone());
                let children = items.iter().map(|item| self.solution_item(&id, item)).collect();
                self.folder = outer;
                self.item(id, name.clone(), NodeKind::SolutionFolder, &path, children)
            }
            SolutionItem::Project(project) => {
                let id = SharedString::from(format!("{parent}/projeto:{}", project.file.display()));
                if !project.exists {
                    let label = format!("{} (não encontrado)", project.name);
                    return self.item(id, label, NodeKind::MissingProject, &project.file, vec![]);
                }
                let outer = self.project.replace(project.file.clone());
                let children = self.dir(&id, project.dir());
                self.project = outer;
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
        NodeKind::SolutionFolder | NodeKind::Folder | NodeKind::Pending => {
            (AppIcon::Folder, colors.amber)
        }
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
        let explorer = this.clone();
        let focus_handle = self.focus_handle.clone();
        // The name field takes the place of one node's label.
        let editing = Rc::new(
            self.naming_node().and_then(|id| self.naming_field(&id, cx).map(|field| (id, field))),
        );
        // A cut item, and what is inside it, is shown faded until it is pasted.
        let startup = self.startup.clone();
        let cut = match &self.clipboard {
            Some(Clip::Cut(path)) => Some(path.clone()),
            _ => None,
        };
        v_flex()
            .size_full()
            .py_1()
            .bg(cx.theme().popover)
            .key_context("Explorer")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &ExplorerOpen, _, cx| this.open_selected(cx)))
            .on_action(cx.listener(|this, _: &ExplorerNewItem, _, cx| {
                this.run_on_selected(ExplorerCommand::NewItem, cx);
            }))
            .on_action(cx.listener(|this, _: &ExplorerRename, _, cx| {
                this.run_on_selected(ExplorerCommand::Rename, cx);
            }))
            .on_action(cx.listener(|this, _: &ExplorerDelete, _, cx| {
                this.run_on_selected(ExplorerCommand::Delete, cx);
            }))
            .on_action(cx.listener(|this, _: &ExplorerCopy, _, cx| {
                this.run_on_selected(ExplorerCommand::Copy, cx);
            }))
            .on_action(cx.listener(|this, _: &ExplorerCut, _, cx| {
                this.run_on_selected(ExplorerCommand::Cut, cx);
            }))
            .on_action(cx.listener(|this, _: &ExplorerPaste, _, cx| {
                this.run_on_selected(ExplorerCommand::Paste, cx);
            }))
            .on_action(cx.listener(|this, _: &ExplorerCancelCut, _, cx| match this.clipboard {
                Some(Clip::Cut(_)) => this.clear_clipboard(cx),
                _ => cx.propagate(),
            }))
            .child(
                tree(&self.tree, move |index, entry, selected, _, cx| {
                    let id = entry.item().id.clone();
                    let Some(node) = nodes.get(&id) else { return ListItem::new(index) };
                    let (icon, color) = icon_for(node, cx);
                    let arrow = match (entry.is_folder(), entry.is_expanded()) {
                        (false, _) => None,
                        (true, true) => Some(gpui_kit::component::IconName::ChevronDown),
                        (true, false) => Some(gpui_kit::component::IconName::ChevronRight),
                    };
                    // As in Visual Studio: the solution and the startup project in bold.
                    let is_strong = match node.kind {
                        NodeKind::Solution => true,
                        NodeKind::Project => startup.as_ref() == Some(&node.path),
                        _ => false,
                    };
                    let is_cut = cut.as_ref().is_some_and(|cut| node.path.starts_with(cut));
                    let this = this.clone();
                    let editing = editing.clone();
                    let shown = id.clone();
                    let field = match editing.as_ref() {
                        Some((editing, field)) if *editing == shown => Some(field.element(cx)),
                        _ => None,
                    };
                    ListItem::new(index)
                        .h(ui(26.))
                        .text_size(ui(13.))
                        .px_2()
                        .selected(selected)
                        .when(is_cut, |row| row.opacity(0.5))
                        .on_click(move |event, _, cx| {
                            let permanent = event.click_count() == 2;
                            this.update(cx, |this, cx| this.open(&id, permanent, cx)).ok();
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
                                .map(|row| match field {
                                    Some(field) => row.flex_1().child(field),
                                    None => row.child(
                                        div()
                                            .truncate()
                                            .when(is_strong, |label| label.font_semibold())
                                            .child(entry.item().label.clone()),
                                    ),
                                }),
                        )
                })
                .context_menu(move |index, _, menu, window, cx| {
                    let found =
                        explorer.update(cx, |this, cx| this.menu_at(index, cx)).ok().flatten();
                    let Some((target, items)) = found else { return menu };
                    let menu = menu.action_context(focus_handle.clone());
                    fill_menu(menu, &items, &explorer, &target, window, cx)
                }),
            )
    }
}
