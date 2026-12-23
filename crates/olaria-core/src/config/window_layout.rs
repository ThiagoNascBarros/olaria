//! Where the tool windows are: docked at a side, floating in a window of their own, or hidden.
//!
//! Unlike the document tabs, which belong to a solution, this is how the user likes the whole
//! program, so one file serves every solution. It also keeps the sizes given to panes and columns.

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};

use serde::{Deserialize, Serialize};

use super::layout::SplitAxis;
use crate::support::fs::{read_json, write_json};

/// A side can be neither too thin to grab nor larger than any screen.
const SIDE_SIZES: std::ops::RangeInclusive<f32> = 120. ..=4000.;
/// The smallest floating window that is still usable.
const SMALLEST_FRAME: (f32, f32) = (200., 120.);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    Bottom,
}

impl Side {
    pub const ALL: [Self; 3] = [Self::Left, Self::Right, Self::Bottom];
}

/// The tools that exist from the start and the side of each one. The others, such as the
/// terminals, are created when asked for.
pub const TOOLS: [(&str, Side); 7] = [
    ("explorer", Side::Right),
    ("git", Side::Right),
    ("tests", Side::Right),
    ("output", Side::Bottom),
    ("problems", Side::Bottom),
    ("find", Side::Bottom),
    ("test-result", Side::Bottom),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolNode {
    /// Groups next to each other. `ratios` is each child's share of the space, in thousandths.
    Split { axis: SplitAxis, ratios: Vec<u16>, children: Vec<ToolNode> },
    /// Tools that share a place. `active` is the index of the one on screen.
    Group { tools: Vec<String>, active: usize },
}

impl ToolNode {
    fn walk<'a>(&'a self, visit: &mut impl FnMut(&'a str)) {
        match self {
            Self::Split { children, .. } => children.iter().for_each(|child| child.walk(visit)),
            Self::Group { tools, .. } => tools.iter().for_each(|tool| visit(tool)),
        }
    }

    /// Keeps the tools that `keep` accepts. A group left empty disappears, and a split left with
    /// one child gives its place to it.
    fn retain(self, keep: &mut impl FnMut(&str) -> bool) -> Option<Self> {
        match self {
            Self::Group { tools, active } => {
                let shown = tools.get(active).cloned();
                let tools: Vec<_> = tools.into_iter().filter(|tool| keep(tool)).collect();
                let active = tools.iter().position(|it| Some(it) == shown.as_ref()).unwrap_or(0);
                (!tools.is_empty()).then_some(Self::Group { tools, active })
            }
            Self::Split { axis, ratios, children } => {
                let ratios = ratios.into_iter().chain(std::iter::repeat(0));
                let (ratios, mut children): (Vec<_>, Vec<_>) = children
                    .into_iter()
                    .zip(ratios)
                    .filter_map(|(child, ratio)| Some((ratio, child.retain(keep)?)))
                    .unzip();
                match children.len() {
                    0 | 1 => children.pop(),
                    _ => Some(Self::Split { axis, ratios, children }),
                }
            }
        }
    }

    fn first_group(&mut self) -> Option<&mut Vec<String>> {
        match self {
            Self::Group { tools, .. } => Some(tools),
            Self::Split { children, .. } => children.iter_mut().find_map(Self::first_group),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SideLayout {
    pub open: bool,
    /// The width of a side, or the height of the bottom, at 100% scale.
    pub size: f32,
    pub root: Option<ToolNode>,
}

impl Default for SideLayout {
    fn default() -> Self {
        Self { open: true, size: 320., root: None }
    }
}

/// A window of its own: where it is on the screen and its size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The place where a tool was last seen, to bring it back there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Home {
    Side(Side),
    Floating(Frame),
    /// Among the documents.
    Document,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowLayout {
    pub left: SideLayout,
    pub right: SideLayout,
    pub bottom: SideLayout,
    pub floating: BTreeMap<String, Frame>,
    pub documents: BTreeSet<String>,
    pub homes: BTreeMap<String, Home>,
    /// The side each tool was docked at before it left for a window or the documents.
    pub sides: BTreeMap<String, Side>,
    /// Sizes given to panes and columns, by name, at 100% scale.
    pub sizes: BTreeMap<String, f32>,
}

impl Default for WindowLayout {
    fn default() -> Self {
        let group = |side| {
            let tools = TOOLS.iter().filter(|(_, at)| *at == side);
            let tools = tools.map(|(name, _)| (*name).to_owned()).collect();
            Some(ToolNode::Group { tools, active: 0 })
        };
        Self {
            left: SideLayout::default(),
            right: SideLayout { root: group(Side::Right), ..SideLayout::default() },
            bottom: SideLayout { size: 200., root: group(Side::Bottom), ..SideLayout::default() },
            floating: BTreeMap::new(),
            documents: BTreeSet::new(),
            homes: BTreeMap::new(),
            sides: BTreeMap::new(),
            sizes: BTreeMap::new(),
        }
    }
}

impl WindowLayout {
    pub fn load(path: &Path) -> io::Result<Self> {
        let mut layout: Self = read_json(path)?;
        layout.tidy();
        Ok(layout)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_json(path, self)
    }

    pub fn side(&self, side: Side) -> &SideLayout {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
            Side::Bottom => &self.bottom,
        }
    }

    pub fn side_mut(&mut self, side: Side) -> &mut SideLayout {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
            Side::Bottom => &mut self.bottom,
        }
    }

    /// The tools of a side, group by group.
    pub fn tools_at(&self, side: Side) -> Vec<&str> {
        let mut tools = Vec::new();
        if let Some(root) = &self.side(side).root {
            root.walk(&mut |tool| tools.push(tool));
        }
        tools
    }

    /// Where a tool goes when it shows up again; `usual` if it was never moved.
    pub fn home(&self, tool: &str, usual: Home) -> Home {
        self.homes.get(tool).copied().unwrap_or(usual)
    }

    /// The side a floating tool docks at.
    pub fn dock_side(&self, tool: &str, usual: Side) -> Side {
        self.sides.get(tool).copied().unwrap_or(usual)
    }

    /// Every tool where it was at first. The sizes of columns and panes inside the tools stay.
    pub fn reset(&mut self) {
        *self = Self { sizes: std::mem::take(&mut self.sizes), ..Self::default() };
    }

    /// Fixes what an old or edited file may have wrong: a tool in two places or unknown, sizes
    /// that make no sense, and tools that did not exist when it was saved.
    fn tidy(&mut self) {
        let is_known = |tool: &str| TOOLS.iter().any(|(name, _)| *name == tool);
        let mut placed = BTreeSet::new();
        for side in Side::ALL {
            let layout = self.side_mut(side);
            layout.root = layout.root.take().and_then(|root| {
                root.retain(&mut |tool| is_known(tool) && placed.insert(tool.to_owned()))
            });
            layout.size = match layout.size.is_finite() {
                true => layout.size.clamp(*SIDE_SIZES.start(), *SIDE_SIZES.end()),
                false => SideLayout::default().size,
            };
        }
        self.floating.retain(|tool, _| is_known(tool) && placed.insert(tool.clone()));
        self.documents.retain(|tool| is_known(tool) && placed.insert(tool.clone()));
        let homes = self.homes.values_mut().filter_map(|home| match home {
            Home::Floating(frame) => Some(frame),
            _ => None,
        });
        for frame in self.floating.values_mut().chain(homes) {
            frame.width = frame.width.max(SMALLEST_FRAME.0);
            frame.height = frame.height.max(SMALLEST_FRAME.1);
        }
        self.sizes.retain(|_, size| size.is_finite() && *size > 0.);
        for (tool, side) in TOOLS {
            // One with a home and no place was hidden by the user.
            if placed.contains(tool) || self.homes.contains_key(tool) {
                continue;
            }
            let layout = self.side_mut(side);
            match layout.root.as_mut().and_then(ToolNode::first_group) {
                Some(group) => group.push(tool.to_owned()),
                None => {
                    let tools = vec![tool.to_owned()];
                    layout.root = Some(ToolNode::Group { tools, active: 0 });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(tools: &[&str], active: usize) -> ToolNode {
        ToolNode::Group { tools: tools.iter().map(|it| (*it).to_owned()).collect(), active }
    }

    const FRAME: Frame = Frame { x: 10., y: 20., width: 400., height: 500. };

    #[test]
    fn starts_like_visual_studio_and_survives_the_disk() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state/window-layout.json");
        let mut layout = WindowLayout::load(&file).unwrap();
        assert_eq!(layout, WindowLayout::default());
        assert_eq!(layout.tools_at(Side::Right), ["explorer", "git", "tests"]);
        assert!(layout.tools_at(Side::Left).is_empty());

        layout.left.root = Some(group(&["explorer"], 0));
        layout.right.root = Some(ToolNode::Split {
            axis: SplitAxis::Vertical,
            ratios: vec![400, 600],
            children: vec![group(&["git"], 0), group(&["output", "problems"], 1)],
        });
        layout.bottom.root = Some(group(&["find"], 0));
        layout.floating.insert("tests".into(), FRAME);
        layout.documents.insert("test-result".into());
        layout.homes.insert("bookmarks".into(), Home::Side(Side::Left));
        layout.homes.insert("tests".into(), Home::Floating(FRAME));
        layout.sizes.insert("git.autor".into(), 90.);
        layout.save(&file).unwrap();
        assert_eq!(WindowLayout::load(&file).unwrap(), layout);
    }

    #[test]
    fn a_damaged_file_still_has_every_tool_once() {
        let mut layout = WindowLayout::default();
        layout.left.size = f32::NAN;
        layout.right.size = 2.;
        layout.left.root = Some(ToolNode::Split {
            axis: SplitAxis::Vertical,
            ratios: vec![500],
            children: vec![group(&["explorer", "sumiu"], 1), group(&["inventada"], 0)],
        });
        layout.bottom.root = None;
        layout.floating.insert("explorer".into(), FRAME);
        layout.floating.insert("git".into(), Frame { width: 1., ..FRAME });
        layout.sizes.insert("x".into(), -3.);
        layout.tidy();
        assert_eq!(layout.left.root, Some(group(&["explorer"], 0)));
        assert_eq!((layout.left.size, layout.right.size), (320., 120.));
        assert_eq!(layout.tools_at(Side::Right), ["git", "tests"]);
        let bottom = ["output", "problems", "find", "test-result"];
        assert_eq!(layout.tools_at(Side::Bottom), bottom);
        assert!(layout.floating.is_empty() && layout.sizes.is_empty());
    }

    #[test]
    fn hidden_tools_stay_hidden_and_remember_their_place() {
        let mut layout = WindowLayout::default();
        layout.right.root = Some(group(&["explorer", "tests"], 0));
        layout.homes.insert("git".into(), Home::Side(Side::Left));
        layout.tidy();
        assert_eq!(layout.tools_at(Side::Right), ["explorer", "tests"]);
        assert_eq!(layout.home("git", Home::Side(Side::Right)), Home::Side(Side::Left));
        assert_eq!(layout.home("terminal", Home::Document), Home::Document);

        layout.sides.insert("git".into(), Side::Bottom);
        assert_eq!(layout.dock_side("git", Side::Right), Side::Bottom);
        layout.sizes.insert("git.autor".into(), 90.);
        layout.reset();
        assert_eq!(layout.tools_at(Side::Right), ["explorer", "git", "tests"]);
        assert_eq!(layout.sizes["git.autor"], 90.);
    }
}
