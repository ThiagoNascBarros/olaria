//! How the editor's tabs were arranged: groups, splits, pinned tabs and divided documents.
//!
//! Saved with the solution's session, so reopening it brings the same arrangement back. The
//! preview tab is never saved: it is a look at a file, not something the user opened.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::files::remap;

/// Which way the children of a split are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitAxis {
    /// Side by side, as "Novo Grupo de Guias Vertical" makes.
    Horizontal,
    /// One above the other, as "Novo Grupo de Guias Horizontal" makes.
    Vertical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocumentLayout {
    /// The tree of groups in the editor area.
    pub root: LayoutNode,
}

impl Default for DocumentLayout {
    fn default() -> Self {
        Self { root: LayoutNode::Group { tabs: Vec::new(), active: 0 } }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutNode {
    /// Groups next to each other. `ratios` is each child's share of the space, in thousandths.
    Split { axis: SplitAxis, ratios: Vec<u16>, children: Vec<LayoutNode> },
    /// A tab group. `active` is the index of the tab on screen.
    Group { tabs: Vec<TabEntry>, active: usize },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabEntry {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// 0 for the document's own tab; 2, 3… for the tabs made with "Nova Janela".
    #[serde(default, skip_serializing_if = "is_zero")]
    pub view: u8,
    /// Where the document is divided ("Dividir"): the share of the height above the divider, in
    /// thousandths.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<u16>,
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

impl TabEntry {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), pinned: false, view: 0, split: None }
    }
}

impl DocumentLayout {
    /// Every tab, group by group, in order.
    pub fn tabs(&self) -> Vec<&TabEntry> {
        let mut tabs = Vec::new();
        self.root.walk(&mut |node| {
            if let LayoutNode::Group { tabs: group, .. } = node {
                tabs.extend(group);
            }
        });
        tabs
    }

    /// Points the tabs of `from`, or of files inside it, to the same place in `to`.
    pub fn remap_paths(&mut self, from: &Path, to: &Path) {
        self.root.for_each_tab(&mut |tab| {
            if let Some(new) = remap(&tab.path, from, to) {
                tab.path = new;
            }
        });
    }

    /// Keeps only the tabs `keep` accepts. Groups left empty disappear, and so does a split left
    /// with a single child, which takes its place.
    pub fn retain(&mut self, keep: impl Fn(&TabEntry) -> bool) {
        let root = std::mem::replace(&mut self.root, LayoutNode::empty());
        self.root = root.retain(&keep).unwrap_or_else(LayoutNode::empty);
    }

    /// Forgets the tabs of `path` and of everything inside it, after it was deleted.
    pub fn forget_under(&mut self, path: &Path) {
        self.retain(|tab| !tab.path.starts_with(path));
    }

    pub fn is_empty(&self) -> bool {
        self.tabs().is_empty()
    }
}

impl LayoutNode {
    pub fn empty() -> Self {
        Self::Group { tabs: Vec::new(), active: 0 }
    }

    /// Depth-first, the node before its children.
    pub fn walk<'a>(&'a self, f: &mut impl FnMut(&'a LayoutNode)) {
        f(self);
        if let Self::Split { children, .. } = self {
            children.iter().for_each(|child| child.walk(f));
        }
    }

    fn for_each_tab(&mut self, f: &mut impl FnMut(&mut TabEntry)) {
        match self {
            Self::Split { children, .. } => {
                children.iter_mut().for_each(|child| child.for_each_tab(f))
            }
            Self::Group { tabs, .. } => tabs.iter_mut().for_each(f),
        }
    }

    fn retain(self, keep: &impl Fn(&TabEntry) -> bool) -> Option<Self> {
        match self {
            Self::Group { tabs, active } => {
                let shown = tabs.get(active).cloned();
                let tabs: Vec<_> = tabs.into_iter().filter(|tab| keep(tab)).collect();
                if tabs.is_empty() {
                    return None;
                }
                // The tab that was on screen stays on screen if it remains, else its neighbour.
                let active = shown
                    .and_then(|shown| tabs.iter().position(|tab| *tab == shown))
                    .unwrap_or(active.min(tabs.len() - 1));
                Some(Self::Group { tabs, active })
            }
            Self::Split { axis, ratios, children } => {
                let (ratios, mut children): (Vec<u16>, Vec<Self>) = children
                    .into_iter()
                    .zip(ratios.into_iter().chain(std::iter::repeat(0)))
                    .filter_map(|(child, ratio)| Some((ratio, child.retain(keep)?)))
                    .unzip();
                match children.len() {
                    0 => None,
                    1 => children.pop(),
                    _ => Some(Self::Split { axis, ratios: normalize(ratios), children }),
                }
            }
        }
    }
}

/// Shares in thousandths that add up to 1000. Without usable values, the space is divided
/// equally.
pub fn normalize(ratios: Vec<u16>) -> Vec<u16> {
    let total: u32 = ratios.iter().map(|ratio| u32::from(*ratio)).sum();
    let count = ratios.len().max(1) as u32;
    let share = |ratio: u16| match total {
        0 => 1000 / count,
        _ => u32::from(ratio) * 1000 / total,
    };
    ratios.into_iter().map(|ratio| share(ratio) as u16).collect()
}

/// Shares in thousandths from measured sizes, such as pixels.
pub fn ratios_of(sizes: &[f32]) -> Vec<u16> {
    let usable = |size: f32| if size.is_finite() && size > 0. { size } else { 0. };
    let total: f32 = sizes.iter().copied().map(usable).sum();
    let raw = sizes.iter().map(|size| match total > 0. {
        true => (usable(*size) / total * 1000.).round() as u16,
        false => 0,
    });
    normalize(raw.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(paths: &[&str], active: usize) -> LayoutNode {
        LayoutNode::Group { tabs: paths.iter().map(|path| TabEntry::new(*path)).collect(), active }
    }

    fn two_groups() -> DocumentLayout {
        DocumentLayout {
            root: LayoutNode::Split {
                axis: SplitAxis::Horizontal,
                ratios: vec![600, 400],
                children: vec![
                    group(&["/p/Program.cs", "/p/Mod/Pedido.cs"], 1),
                    group(&["/p/Mod/Item.cs"], 0),
                ],
            },
        }
    }

    #[test]
    fn round_trips_through_json_and_old_sessions_still_load() {
        let mut layout = two_groups();
        if let LayoutNode::Split { children, .. } = &mut layout.root
            && let LayoutNode::Group { tabs, .. } = &mut children[0]
        {
            tabs[0].pinned = true;
            tabs[1].view = 2;
            tabs[1].split = Some(500);
        }
        let json = serde_json::to_string(&layout).unwrap();
        assert_eq!(serde_json::from_str::<DocumentLayout>(&json).unwrap(), layout);
        // Plain tabs carry only their path.
        assert!(json.contains(r#"{"path":"/p/Mod/Item.cs"}"#), "{json}");
        assert_eq!(
            serde_json::from_str::<DocumentLayout>("{}").unwrap(),
            DocumentLayout::default()
        );
    }

    #[test]
    fn retain_drops_empty_groups_and_collapses_the_split() {
        let mut layout = two_groups();
        layout.forget_under(Path::new("/p/Mod"));
        assert_eq!(layout.root, group(&["/p/Program.cs"], 0));

        let mut layout = two_groups();
        layout.retain(|tab| tab.path != Path::new("/p/Program.cs"));
        let LayoutNode::Split { ratios, children, .. } = &layout.root else { panic!() };
        assert_eq!(children[0], group(&["/p/Mod/Pedido.cs"], 0));
        assert_eq!(ratios, &[600, 400]);

        let mut layout = two_groups();
        layout.retain(|_| false);
        assert!(layout.is_empty());
    }

    #[test]
    fn missing_files_are_skipped_and_the_shown_tab_stays_shown() {
        let mut layout = DocumentLayout { root: group(&["/a", "/sumiu", "/b"], 2) };
        layout.retain(|tab| tab.path != Path::new("/sumiu"));
        assert_eq!(layout.root, group(&["/a", "/b"], 1));
    }

    #[test]
    fn remap_follows_a_renamed_folder() {
        let mut layout = two_groups();
        layout.remap_paths(Path::new("/p/Mod"), Path::new("/p/Dominio"));
        let paths: Vec<_> = layout.tabs().iter().map(|tab| tab.path.clone()).collect();
        assert_eq!(
            paths,
            [
                PathBuf::from("/p/Program.cs"),
                "/p/Dominio/Pedido.cs".into(),
                "/p/Dominio/Item.cs".into()
            ]
        );
    }

    #[test]
    fn normalize_divides_equally_without_usable_values() {
        assert_eq!(normalize(vec![2, 2]), [500, 500]);
        assert_eq!(normalize(vec![0, 0]), [500, 500]);
        assert_eq!(normalize(vec![3, 1]), [750, 250]);
        assert_eq!(ratios_of(&[600., 200.]), [750, 250]);
        assert_eq!(ratios_of(&[f32::NAN, 0.]), [500, 500]);
    }
}
