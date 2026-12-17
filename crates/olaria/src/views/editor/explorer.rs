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
    Subscription, WeakEntity, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        list::ListItem,
        menu::{PopupMenu, PopupMenuItem},
        tree::{TreeEvent, TreeItem, TreeState, tree},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::dotnet::solution::{DirEntry, Solution, SolutionItem, SolutionKind};

use super::context_menu::{
    ExplorerCommand, MenuContext, MenuItem, Ready, Target, TargetKind, menu_for,
};
use crate::{
    actions::{
        ExplorerCopy, ExplorerCut, ExplorerDelete, ExplorerNewItem, ExplorerOpen, ExplorerPaste,
        ExplorerRename,
    },
    assets::AppIcon,
    theme::{accents, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplorerEvent {
    /// The folder's contents must be read and passed to [`ExplorerPanel::set_dir`].
    LoadDir(PathBuf),
    OpenFile(PathBuf),
    /// A command chosen in the right-click menu or by its shortcut.
    Command(ExplorerCommand, Target),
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
    /// `.csproj` of the project that holds the node, the project itself included.
    project: Option<PathBuf>,
}

type Nodes = HashMap<SharedString, Node>;

pub struct ExplorerPanel {
    solution: Solution,
    dirs: HashMap<PathBuf, Result<Vec<DirEntry>, SharedString>>,
    expanded: HashSet<SharedString>,
    nodes: Rc<Nodes>,
    tree: Entity<TreeState>,
    /// Commands that already work, the only ones the menu and the shortcuts offer.
    ready: Ready,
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
            ready: Ready::default(),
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
        let mut builder = Builder {
            dirs: &self.dirs,
            expanded: &self.expanded,
            nodes: Nodes::default(),
            project: None,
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
        self.tree.update(cx, |tree, cx| {
            let selected = tree.selected_item().map(|item| item.id.clone());
            tree.set_items(vec![root], cx);
            let index = selected.and_then(|id| tree.index_of(&id));
            tree.set_selected_index(index, cx);
        });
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
            self.open(&id, cx);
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
            NodeKind::Error => return None,
        };
        Some(Target { kind, path: node.path.clone(), project: node.project.clone() })
    }

    fn menu_context(&self) -> MenuContext {
        MenuContext {
            ready: self.ready,
            // Copying and cutting arrive with OLARIA-016 and OLARIA-017.
            has_clipboard: false,
            solution_kind: self.solution.kind,
            // The startup project arrives with OLARIA-020.
            is_startup: false,
        }
    }

    /// Selects the node and gives its menu, as a right click does.
    fn menu_at(&mut self, index: usize, cx: &mut Context<Self>) -> Option<(Target, Vec<MenuItem>)> {
        let id = self.tree.read(cx).entry(index)?.item().id.clone();
        self.tree.update(cx, |tree, cx| tree.set_selected_index(Some(index), cx));
        let target = self.target_of(&id)?;
        let items = menu_for(&target, &self.menu_context());
        Some((target, items))
    }

    /// Runs a command on the selected node, if it is ready and its menu offers it.
    fn run_on_selected(&mut self, command: ExplorerCommand, cx: &mut Context<Self>) {
        let Some(target) = self.selected_id(cx).and_then(|id| self.target_of(&id)) else {
            return;
        };
        if offers(&menu_for(&target, &self.menu_context()), command) {
            self.run(command, target, cx);
        }
    }

    fn run(&mut self, command: ExplorerCommand, target: Target, cx: &mut Context<Self>) {
        cx.emit(ExplorerEvent::Command(command, target));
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
    /// Project being built, for the nodes inside it.
    project: Option<PathBuf>,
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
        self.nodes.insert(id.clone(), Node { kind, path: path.to_path_buf(), project });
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

/// Whether the menu (or one of its submenus) offers the command, enabled.
fn offers(items: &[MenuItem], wanted: ExplorerCommand) -> bool {
    items.iter().any(|item| match item {
        MenuItem::Command { command, enabled, .. } => *command == wanted && *enabled,
        MenuItem::Submenu { items, .. } => offers(items, wanted),
        MenuItem::Separator => false,
    })
}

/// The shortcut shown next to a command; the binding lives in `actions.rs`.
fn shortcut_of(command: ExplorerCommand) -> Option<Box<dyn gpui_kit::Action>> {
    Some(match command {
        ExplorerCommand::Open => Box::new(ExplorerOpen),
        ExplorerCommand::NewItem => Box::new(ExplorerNewItem),
        ExplorerCommand::Rename => Box::new(ExplorerRename),
        ExplorerCommand::Delete => Box::new(ExplorerDelete),
        ExplorerCommand::Copy => Box::new(ExplorerCopy),
        ExplorerCommand::Cut => Box::new(ExplorerCut),
        ExplorerCommand::Paste => Box::new(ExplorerPaste),
        ExplorerCommand::Build => Box::new(crate::actions::Build),
        _ => return None,
    })
}

/// Fills the popup with the menu model. Choosing a command emits it for `target`.
fn fill_menu(
    mut menu: PopupMenu,
    items: &[MenuItem],
    explorer: &WeakEntity<ExplorerPanel>,
    target: &Target,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    for item in items {
        menu = match item {
            MenuItem::Separator => menu.separator(),
            MenuItem::Command { command, label, icon, enabled } => {
                let (command, explorer, target) = (*command, explorer.clone(), target.clone());
                let entry = PopupMenuItem::new(*label)
                    .icon(Icon::new(*icon))
                    .disabled(!enabled)
                    .when_some(shortcut_of(command), PopupMenuItem::action)
                    .on_click(move |_, _, cx| {
                        let target = target.clone();
                        explorer.update(cx, |this, cx| this.run(command, target, cx)).ok();
                    });
                menu.item(entry)
            }
            MenuItem::Submenu { label, icon, items } => {
                let (items, explorer, target) = (items.clone(), explorer.clone(), target.clone());
                menu.submenu_with_icon(
                    Some(Icon::new(*icon)),
                    *label,
                    window,
                    cx,
                    move |menu, window, cx| fill_menu(menu, &items, &explorer, &target, window, cx),
                )
            }
        };
    }
    menu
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
        let explorer = this.clone();
        let focus_handle = self.focus_handle.clone();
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
