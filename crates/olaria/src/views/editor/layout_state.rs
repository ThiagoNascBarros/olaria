//! The arrangement of the tabs, as saved with the session and put back when the solution opens.

use std::{collections::HashMap, path::PathBuf};

use gpui_kit::{
    App, Axis, Context, Entity, Window,
    component::dock::{DockLayout, DockPlacement, PaneNode, PaneRef, PanelId, panel_handle},
    px,
};
use olaria_core::config::layout::{DocumentLayout, LayoutNode, SplitAxis, TabEntry, ratios_of};

use super::{DocumentPanel, EditorView, groups::DocumentTab};

impl EditorView {
    /// How the tabs are arranged now. The preview tab is left out.
    pub fn document_layout(&self, cx: &App) -> Option<DocumentLayout> {
        let dock = self.dock.read(cx);
        let root = self.layout_node(dock.layout(DockPlacement::Center)?.root(), cx)?;
        Some(DocumentLayout { root })
    }

    fn layout_node(&self, node: &PaneNode, cx: &App) -> Option<LayoutNode> {
        match node.kind() {
            PaneRef::Tabs { panels, active_ix } => {
                let shown = panels.get(active_ix).copied();
                let kept: Vec<_> = panels
                    .iter()
                    .filter_map(|panel| Some((*panel, self.tab_entry(*panel, cx)?)))
                    .collect();
                if kept.is_empty() {
                    return None;
                }
                let active = kept.iter().position(|(panel, _)| Some(*panel) == shown).unwrap_or(0);
                let tabs = kept.into_iter().map(|(_, entry)| entry).collect();
                Some(LayoutNode::Group { tabs, active })
            }
            PaneRef::Split { axis, children, sizes } => {
                let (sizes, mut children): (Vec<f32>, Vec<LayoutNode>) = children
                    .iter()
                    .zip(sizes.iter())
                    .filter_map(|(child, size)| {
                        let size = size.map(f32::from).unwrap_or(0.);
                        Some((size, self.layout_node(child, cx)?))
                    })
                    .unzip();
                match children.len() {
                    0 => None,
                    1 => children.pop(),
                    _ => Some(LayoutNode::Split {
                        axis: match axis {
                            Axis::Horizontal => SplitAxis::Horizontal,
                            Axis::Vertical => SplitAxis::Vertical,
                        },
                        ratios: ratios_of(&sizes),
                        children,
                    }),
                }
            }
        }
    }

    fn tab_entry(&self, panel: PanelId, cx: &App) -> Option<TabEntry> {
        match self.tab_of(panel)? {
            DocumentTab::Document(document) => {
                let document = document.read(cx);
                let tab = document.tab();
                (!tab.preview && document.metadata().is_none()).then(|| TabEntry {
                    path: document.document().path().to_path_buf(),
                    pinned: tab.pinned,
                    view: 0,
                    split: document.split_ratio().map(|ratio| (ratio * 1000.).round() as u16),
                })
            }
            DocumentTab::View(view) => {
                let view = view.read(cx);
                Some(TabEntry {
                    path: view.source().read(cx).document().path().to_path_buf(),
                    pinned: view.pinned,
                    view: view.number(),
                    split: None,
                })
            }
        }
    }

    /// Puts restored documents in their groups. Documents the layout does not mention, as in
    /// sessions saved before it, go to the active group; tabs of files that no longer open are
    /// skipped.
    pub fn restore_layout(
        &mut self,
        layout: Option<&DocumentLayout>,
        documents: Vec<Entity<DocumentPanel>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let by_path: HashMap<PathBuf, Entity<DocumentPanel>> = documents
            .iter()
            .map(|document| (document.read(cx).document().path().to_path_buf(), document.clone()))
            .collect();
        let mut placed = Vec::new();
        let center =
            layout.and_then(|layout| self.build(&layout.root, &by_path, &mut placed, window, cx));
        if let Some(center) = center {
            self.dock.update(cx, |dock, cx| dock.set_center(center, window, cx));
        }
        for document in documents.iter().filter(|document| !placed.contains(document)) {
            self.dock.update(cx, |dock, cx| {
                let handle = panel_handle(document.clone());
                dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
            });
        }
        self.restore_document_tools(window, cx);
        cx.notify();
    }

    fn build(
        &mut self,
        node: &LayoutNode,
        documents: &HashMap<PathBuf, Entity<DocumentPanel>>,
        placed: &mut Vec<Entity<DocumentPanel>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<DockLayout> {
        match node {
            LayoutNode::Group { tabs, active } => {
                let mut layout = DockLayout::tabs();
                let mut count = 0;
                let mut shown = 0;
                for (ix, tab) in tabs.iter().enumerate() {
                    let Some(document) = documents.get(&tab.path) else { continue };
                    let handle = match tab.view {
                        0 if placed.contains(document) => continue,
                        0 => {
                            placed.push(document.clone());
                            let split = tab.split.map(|split| f32::from(split) / 1000.);
                            document.update(cx, |document, cx| {
                                let mut state = document.tab();
                                state.pinned = tab.pinned;
                                document.set_tab(state, cx);
                                if let Some(split) = split {
                                    document.split_at(split, window, cx);
                                }
                            });
                            panel_handle(document.clone())
                        }
                        _ => {
                            let views = self.views_of(document, cx).len();
                            let number = u8::try_from(views + 2).unwrap_or(u8::MAX);
                            let view = self.create_view(document, number, window, cx);
                            view.update(cx, |view, _| view.pinned = tab.pinned);
                            document.update(cx, |document, cx| {
                                let mut state = document.tab();
                                state.views = views + 2;
                                document.set_tab(state, cx);
                            });
                            panel_handle(view)
                        }
                    };
                    if ix == *active {
                        shown = count;
                    }
                    layout = layout.panel_view(handle, cx);
                    count += 1;
                }
                (count > 0).then(|| layout.active_index(shown))
            }
            LayoutNode::Split { axis, ratios, children } => {
                let bounds = self.dock.read(cx).bounds().size;
                let total = match axis {
                    SplitAxis::Horizontal => f32::from(bounds.width),
                    SplitAxis::Vertical => f32::from(bounds.height),
                };
                let mut built: Vec<_> = Vec::new();
                for (ix, child) in children.iter().enumerate() {
                    if let Some(child) = self.build(child, documents, placed, window, cx) {
                        let ratio = ratios.get(ix).map(|ratio| f32::from(*ratio) / 1000.);
                        let size = ratio.filter(|_| total > 0.).map(|ratio| px(total * ratio));
                        built.push((child, size));
                    }
                }
                if built.len() < 2 {
                    return built.pop().map(|(child, _)| child);
                }
                let mut layout = match axis {
                    SplitAxis::Horizontal => DockLayout::h_split(),
                    SplitAxis::Vertical => DockLayout::v_split(),
                };
                for (child, size) in built {
                    layout = layout.child(child, size);
                }
                Some(layout)
            }
        }
    }
}
