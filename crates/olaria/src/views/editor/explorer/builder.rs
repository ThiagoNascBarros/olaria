//! Builds the tree from the solution, the folders read and the filter's result.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
};

use gpui_kit::{
    Hsla, ParentElement as _, SharedString, Styled as _,
    component::{StyledExt as _, h_flex, tree::TreeItem},
    div,
};
use olaria_core::dotnet::{
    dependencies::Dependencies,
    solution::{DirEntry, SolutionItem},
};

use super::{Node, NodeKind, Nodes, filter::Shown, naming::pending_id};

/// Builds the tree items and the identifier index.
///
/// The identifier includes the parent's: the same folder can appear inside two projects.
pub(super) struct Builder<'a> {
    pub(super) dirs: &'a HashMap<PathBuf, Result<Vec<DirEntry>, SharedString>>,
    /// What each project uses, by its `.csproj`, for the "Dependências" node.
    pub(super) dependencies: &'a HashMap<PathBuf, Dependencies>,
    /// Projects that are not loaded, and whether a solution filter hides them.
    pub(super) unloaded: &'a BTreeSet<PathBuf>,
    pub(super) hide_unloaded: bool,
    pub(super) expanded: &'a HashSet<SharedString>,
    /// While searching or filtering: what to show instead of the folders read.
    pub(super) shown: Option<&'a Shown>,
    /// Nodes closed by hand in the filtered tree.
    pub(super) collapsed: &'a HashSet<SharedString>,
    pub(super) nodes: Nodes,
    /// Project being built, for the nodes inside it.
    pub(super) project: Option<PathBuf>,
    /// Solution folder being built, as the relative path of its names.
    pub(super) folder: PathBuf,
    /// Node that shows a new child with a field for its name, first among its children.
    pub(super) pending: Option<SharedString>,
}

impl Builder<'_> {
    fn is_open(&self, id: &SharedString) -> bool {
        match self.shown {
            Some(_) => !self.collapsed.contains(id),
            None => self.expanded.contains(id),
        }
    }

    pub(super) fn item(
        &mut self,
        id: SharedString,
        label: impl Into<SharedString>,
        kind: NodeKind,
        path: &Path,
        children: Vec<TreeItem>,
    ) -> TreeItem {
        let label = label.into();
        let project = match kind {
            NodeKind::Project | NodeKind::MissingProject | NodeKind::UnloadedProject => {
                Some(path.to_path_buf())
            }
            _ => self.project.clone(),
        };
        let mut children = children;
        if self.pending.as_ref() == Some(&id) {
            let pending = pending_id(&id);
            let node = Node::new(NodeKind::Pending, PathBuf::new(), None);
            self.nodes.insert(pending.clone(), node);
            children.insert(0, TreeItem::new(pending, ""));
        }
        let mut node = Node::new(kind, path.to_path_buf(), project);
        if let Some(hit) = self.shown.and_then(|shown| shown.hits.get(path)) {
            // A project shows the name of its `.csproj` without the extension.
            let fits = |range: &Range<usize>| range.end <= label.len();
            node.highlight = hit.highlight.iter().filter(|range| fits(range)).cloned().collect();
            node.by_contents = hit.by_contents;
        }
        self.nodes.insert(id.clone(), node);
        let is_folder = !matches!(
            kind,
            NodeKind::File
                | NodeKind::Error
                | NodeKind::MissingProject
                | NodeKind::UnloadedProject
                | NodeKind::Pending
        );
        let is_open = self.is_open(&id);
        TreeItem::new(id, label).folder(is_folder).expanded(is_open).children(children)
    }

    /// `None` when the filter leaves the item out; `always` keeps it anyway.
    pub(super) fn solution_item(
        &mut self,
        parent: &str,
        item: &SolutionItem,
        always: bool,
    ) -> Option<TreeItem> {
        match item {
            SolutionItem::Folder { name, items } => {
                let id = SharedString::from(format!("{parent}/pasta:{name}"));
                let path = self.folder.join(name);
                let outer = std::mem::replace(&mut self.folder, path.clone());
                let children: Vec<TreeItem> =
                    items.iter().filter_map(|item| self.solution_item(&id, item, false)).collect();
                self.folder = outer;
                if self.shown.is_some() && children.is_empty() && !always {
                    return None;
                }
                Some(self.item(id, name.clone(), NodeKind::SolutionFolder, &path, children))
            }
            SolutionItem::Project(project) => {
                let id = SharedString::from(format!("{parent}/projeto:{}", project.file.display()));
                if let Some(shown) = self.shown {
                    let is_shown = shown.dirs.contains_key(project.dir())
                        || shown.hits.contains_key(&project.file);
                    if !is_shown && !always {
                        return None;
                    }
                }
                if self.unloaded.contains(&project.file) {
                    if self.hide_unloaded {
                        return None;
                    }
                    let label = format!("{} (descarregado)", project.name);
                    let item = self.item(
                        id.clone(),
                        label,
                        NodeKind::UnloadedProject,
                        &project.file,
                        vec![],
                    );
                    if let Some(node) = self.nodes.get_mut(&id) {
                        node.extra.faded = true;
                    }
                    return Some(item);
                }
                if !project.exists {
                    let label = format!("{} (não encontrado)", project.name);
                    return Some(self.item(
                        id,
                        label,
                        NodeKind::MissingProject,
                        &project.file,
                        vec![],
                    ));
                }
                let outer = self.project.replace(project.file.clone());
                let mut children = self.dir(&id, project.dir());
                if self.is_open(&id)
                    && let Some(dependencies) = self.dependencies(&id)
                {
                    children.insert(0, dependencies);
                }
                self.project = outer;
                let item = self.item(
                    id.clone(),
                    project.name.clone(),
                    NodeKind::Project,
                    &project.file,
                    children,
                );
                // As in Visual Studio, a package warning goes up to the project.
                let warning = self.dependencies.get(&project.file).and_then(Dependencies::warning);
                if let Some(node) = self.nodes.get_mut(&id) {
                    node.extra.warning = warning;
                }
                Some(item)
            }
        }
    }

    /// Contents already read from a folder. Only descends into open folders, so link cycles stop.
    pub(super) fn dir(&mut self, parent: &SharedString, path: &Path) -> Vec<TreeItem> {
        if !self.is_open(parent) {
            return Vec::new();
        }
        let entries = match self.shown {
            Some(shown) => match shown.dirs.get(path) {
                Some(entries) => entries,
                None => return Vec::new(),
            },
            None => match self.dirs.get(path) {
                None => return Vec::new(),
                Some(Ok(entries)) => entries,
                Some(Err(message)) => {
                    let id = SharedString::from(format!("{parent}/erro"));
                    return vec![self.item(id, message.clone(), NodeKind::Error, path, vec![])];
                }
            },
        };
        entries
            .iter()
            .map(|entry| {
                let id = SharedString::from(format!("{parent}/{}", entry.name));
                let (kind, children) = match entry.is_dir {
                    true => (NodeKind::Folder, self.dir(&id, &entry.path)),
                    false => (NodeKind::File, Vec::new()),
                };
                let item = self.item(id.clone(), entry.name.clone(), kind, &entry.path, children);
                if let Some(node) = self.nodes.get_mut(&id) {
                    node.hidden = entry.hidden;
                }
                item
            })
            .collect()
    }
}

/// The item `id` somewhere under `item`.
pub(super) fn find_item<'a>(item: &'a TreeItem, id: &SharedString) -> Option<&'a TreeItem> {
    match &item.id == id {
        true => Some(item),
        false => item.children.iter().find_map(|child| find_item(child, id)),
    }
}

/// The node's name with the parts the search found highlighted.
pub(super) fn label(text: &SharedString, highlight: &[Range<usize>], found: Hsla) -> gpui_kit::Div {
    let row = h_flex().min_w_0().overflow_hidden().whitespace_nowrap();
    if highlight.is_empty() {
        return row.child(div().truncate().child(text.clone()));
    }
    let mut parts = Vec::new();
    let mut at = 0;
    for range in highlight {
        let range = range.start.max(at)..range.end;
        if range.is_empty()
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
        {
            continue;
        }
        if at < range.start {
            parts.push(div().child(text[at..range.start].to_string()));
        }
        parts.push(div().font_bold().bg(found).rounded_sm().child(text[range.clone()].to_string()));
        at = range.end;
    }
    if at < text.len() {
        parts.push(div().child(text[at..].to_string()));
    }
    row.children(parts)
}
