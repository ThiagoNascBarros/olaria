//! The tool windows, such as "Soluções" and "Saída": docked at any side, among the documents or in
//! a window of their own, as in Visual Studio (OLARIA-095). The place of each one is kept in the
//! [`arrangement`].

use std::{collections::HashMap, rc::Rc, sync::Arc};

use gpui_kit::{
    AnyWindowHandle, App, Axis, Bounds, Context, Entity, Pixels, Point, SharedString, Window,
    component::dock::{
        BasePanelView, DockArea, DockLayout, DockPlacement, PaneNode, PaneRef, Panel, PanelHandle,
        PanelId, panel_handle,
    },
    point, px, size,
};
use olaria_core::config::{
    layout::{SplitAxis, ratios_of},
    window_layout::{Frame, Home, Side, TOOLS, ToolNode, WindowLayout},
};

use super::{EditorView, floating};
use crate::{theme::ui_px, views::arrangement};

/// Where a new floating window goes, from the corner of the main one.
const FLOAT_OFFSET: f32 = 80.;
/// The tallest a window gets when it leaves a side.
const FLOAT_HEIGHT: f32 = 560.;

/// The dock only removes a panel of a known type.
type Remove = Rc<dyn Fn(&mut DockArea, &mut Window, &mut Context<DockArea>)>;

#[derive(Clone)]
pub(super) struct Tool {
    id: PanelId,
    /// Keeps its place between runs.
    name: SharedString,
    usual: Side,
    handle: Arc<dyn BasePanelView>,
    remove: Remove,
}

struct Floating {
    id: PanelId,
    /// `None` until the system opens it.
    window: Option<AnyWindowHandle>,
    frame: Frame,
}

#[derive(Default)]
pub(super) struct ToolWindows {
    tools: Vec<Tool>,
    floating: Vec<Floating>,
    /// The tool that follows the pointer, and the side it would dock at.
    pub(super) dragging: Option<PanelId>,
    pub(super) target: Option<Side>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolPlace {
    Side(Side),
    Document,
    Floating,
    Hidden,
}

/// What the menu of a tool's tab does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolCommand {
    Float,
    Dock(Side),
    DockAsDocument,
    Hide,
}

pub(super) fn placement_of(side: Side) -> DockPlacement {
    match side {
        Side::Left => DockPlacement::Left,
        Side::Right => DockPlacement::Right,
        Side::Bottom => DockPlacement::Bottom,
    }
}

impl ToolWindows {
    fn get(&self, id: PanelId) -> Option<&Tool> {
        self.tools.iter().find(|tool| tool.id == id)
    }

    fn by_name(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().find(|tool| tool.name == name)
    }

    pub(super) fn register<P: Panel>(
        &mut self,
        panel: &Entity<P>,
        name: impl Into<SharedString>,
        usual: Side,
    ) {
        let panel = panel.clone();
        self.tools.push(Tool {
            id: PanelId::from(panel.entity_id()),
            name: name.into(),
            usual,
            handle: panel_handle(panel.clone()),
            remove: Rc::new(move |dock, window, cx| dock.remove_panel(panel.clone(), window, cx)),
        });
    }

    /// Puts every tool that is known at the start where it was left.
    pub(super) fn arrange(
        &self,
        layout: &WindowLayout,
        dock: &mut DockArea,
        window: &mut Window,
        cx: &mut Context<DockArea>,
    ) {
        for side in Side::ALL {
            let placement = placement_of(side);
            let saved = layout.side(side);
            let length = ui_px(saved.size, cx);
            match saved.root.as_ref().and_then(|root| self.build(root, length, side, cx)) {
                Some(root) => dock.set_dock(placement, root, window, cx),
                None => {
                    dock.remove_dock(placement, window, cx);
                    continue;
                }
            }
            dock.set_dock_size(placement, length, window, cx);
            if dock.is_dock_open(placement) != saved.open {
                dock.toggle_dock(placement, window, cx);
            }
        }
        for name in &layout.documents {
            if let Some(tool) = self.by_name(name) {
                let handle = tool.handle.clone();
                dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
            }
        }
    }

    fn build(&self, node: &ToolNode, length: Pixels, side: Side, cx: &App) -> Option<DockLayout> {
        match node {
            ToolNode::Group { tools, active } => {
                let tools: Vec<_> = tools.iter().filter_map(|name| self.by_name(name)).collect();
                let group = tools.iter().fold(DockLayout::tabs(), |group, tool| {
                    group.panel_view(tool.handle.clone(), cx)
                });
                (!tools.is_empty()).then(|| group.active_index(*active))
            }
            ToolNode::Split { axis, ratios, children } => {
                let mut split = match axis {
                    SplitAxis::Horizontal => DockLayout::h_split(),
                    SplitAxis::Vertical => DockLayout::v_split(),
                };
                // Only the size across the side is known before the first frame. Along it, the
                // proportions are all that matters.
                let is_across = (side == Side::Bottom) == (*axis == SplitAxis::Vertical);
                let total = if is_across { length } else { px(1000.) };
                for (child, ratio) in children.iter().zip(ratios) {
                    let size = total * (f32::from(*ratio) / 1000.);
                    if let Some(child) = self.build(child, size, side, cx) {
                        split = split.child(child, Some(size));
                    }
                }
                Some(split)
            }
        }
    }

    fn node(&self, node: &PaneNode) -> Option<ToolNode> {
        match node.kind() {
            PaneRef::Tabs { panels, active_ix } => {
                let shown = panels.get(active_ix);
                let tools: Vec<_> = panels.iter().filter_map(|id| self.get(*id)).collect();
                let active = tools.iter().position(|tool| Some(&tool.id) == shown).unwrap_or(0);
                let tools = tools.into_iter().map(|tool| tool.name.to_string()).collect::<Vec<_>>();
                (!tools.is_empty()).then_some(ToolNode::Group { tools, active })
            }
            PaneRef::Split { axis, children, sizes } => {
                let (sizes, mut children): (Vec<f32>, Vec<_>) = children
                    .iter()
                    .zip(sizes.iter())
                    .filter_map(|(child, size)| {
                        Some((size.map(f32::from).unwrap_or(0.), self.node(child)?))
                    })
                    .unzip();
                match children.len() {
                    0 | 1 => children.pop(),
                    _ => Some(ToolNode::Split {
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

    fn place(&self, id: PanelId, dock: &DockArea) -> ToolPlace {
        if self.floating.iter().any(|it| it.id == id) {
            return ToolPlace::Floating;
        }
        let holds = |placement| {
            dock.layout(placement).is_some_and(|tree| tree.find_panel_node(id).is_some())
        };
        match Side::ALL.into_iter().find(|side| holds(placement_of(*side))) {
            Some(side) => ToolPlace::Side(side),
            None if holds(DockPlacement::Center) => ToolPlace::Document,
            None => ToolPlace::Hidden,
        }
    }
}

impl EditorView {
    pub(super) fn is_tool(&self, id: PanelId) -> bool {
        self.tool_windows.get(id).is_some()
    }

    pub fn tool_place(&self, id: PanelId, cx: &App) -> ToolPlace {
        self.tool_windows.place(id, self.dock.read(cx))
    }

    /// Like [`Self::tool_place`], by the name that keeps the place between runs.
    pub fn place_of(&self, name: &str, cx: &App) -> Option<ToolPlace> {
        self.tool_windows.by_name(name).map(|tool| self.tool_place(tool.id, cx))
    }

    /// The window of a floating tool, once it is open.
    pub fn floating_window(&self, name: &str) -> Option<AnyWindowHandle> {
        let id = self.tool_windows.by_name(name)?.id;
        self.tool_windows.floating.iter().find(|it| it.id == id)?.window
    }

    /// Adds a tool that was just created, at the place where one like it was last.
    pub(super) fn add_tool<P: Panel>(
        &mut self,
        panel: &Entity<P>,
        name: impl Into<SharedString>,
        usual: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = PanelId::from(panel.entity_id());
        if !self.is_tool(id) {
            self.tool_windows.register(panel, name, usual);
        }
        self.bring_back(id, window, cx);
    }

    /// Takes a tool away for good, wherever it is.
    pub(super) fn remove_tool(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        self.take_out(id, window, cx);
        self.tool_windows.tools.retain(|tool| tool.id != id);
        self.dock_changed(window, cx);
    }

    /// Shows a hidden tool where it was last.
    fn bring_back(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tool) = self.tool_windows.get(id) else { return };
        if self.tool_place(id, cx) != ToolPlace::Hidden {
            return;
        }
        match arrangement::layout(cx).home(&tool.name, Home::Side(tool.usual)) {
            Home::Side(side) => self.put_in(id, placement_of(side), window, cx),
            Home::Document => self.put_in(id, DockPlacement::Center, window, cx),
            Home::Floating(frame) => self.open_floating(id, frame, window, cx),
        }
    }

    /// Whether the side a tool goes to is on screen, before it goes there.
    pub(super) fn is_side_open(&self, name: &str, usual: Side, cx: &App) -> bool {
        match arrangement::layout(cx).home(name, Home::Side(usual)) {
            Home::Side(side) => self.dock.read(cx).is_dock_open(placement_of(side)),
            _ => true,
        }
    }

    /// Closes the side of a tool.
    pub(super) fn close_side_of(
        &mut self,
        id: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let ToolPlace::Side(side) = self.tool_place(id, cx) {
            let placement = placement_of(side);
            self.dock.update(cx, |dock, cx| {
                if dock.is_dock_open(placement) {
                    dock.toggle_dock(placement, window, cx);
                }
            });
        }
    }

    /// Adds or moves a tool to a region of the main window, which opens.
    fn put_in(
        &mut self,
        id: PanelId,
        placement: DockPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tool) = self.tool_windows.get(id) else { return };
        let handle = tool.handle.clone();
        let layout = arrangement::layout(cx);
        self.dock.update(cx, |dock, cx| {
            let is_new = placement != DockPlacement::Center && !dock.has_dock(placement);
            dock.add_panel_view(handle, placement, None, window, cx);
            if is_new {
                let side = Side::ALL.into_iter().find(|side| placement_of(*side) == placement);
                let saved = side.map_or(320., |side| layout.side(side).size);
                dock.set_dock_size(placement, ui_px(saved, cx), window, cx);
            }
        });
        self.dock_changed(window, cx);
    }

    /// Shows a tool where it is, or where it was last. Returns `false` if it is not a tool.
    pub(super) fn show_tool(
        &mut self,
        id: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.is_tool(id) {
            return false;
        }
        self.bring_back(id, window, cx);
        match self.tool_place(id, cx) {
            ToolPlace::Floating => {
                let floating = self.tool_windows.floating.iter().find(|it| it.id == id);
                if let Some(handle) = floating.and_then(|it| it.window) {
                    handle.update(cx, |_, window, _| window.activate_window()).ok();
                }
            }
            ToolPlace::Side(side) => self.dock.update(cx, |dock, cx| {
                let placement = placement_of(side);
                if !dock.is_dock_open(placement) {
                    dock.toggle_dock(placement, window, cx);
                }
                dock.select_panel(id, window, cx);
            }),
            ToolPlace::Document => {
                self.dock.update(cx, |dock, cx| dock.select_panel(id, window, cx));
            }
            ToolPlace::Hidden => {}
        }
        true
    }

    /// Does something to a tool in the window where it is: the focus belongs to a window.
    pub(super) fn in_tool_window<R>(
        &self,
        id: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> Option<R> {
        match self.tool_windows.floating.iter().find(|it| it.id == id) {
            Some(floating) => floating.window?.update(cx, |_, window, cx| act(window, cx)).ok(),
            None => Some(act(window, cx)),
        }
    }

    pub fn tool_command(
        &mut self,
        id: PanelId,
        command: ToolCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            ToolCommand::Float => self.float_tool(id, None, window, cx),
            ToolCommand::Dock(side) => self.dock_tool(id, placement_of(side), window, cx),
            ToolCommand::DockAsDocument => self.dock_tool(id, DockPlacement::Center, window, cx),
            ToolCommand::Hide => self.hide_tool(id, window, cx),
        }
    }

    fn dock_tool(
        &mut self,
        id: PanelId,
        placement: DockPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_floating(id, cx);
        self.put_in(id, placement, window, cx);
        self.show_tool(id, window, cx);
        window.activate_window();
    }

    /// From its own window to the side it left.
    pub(super) fn dock_back(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tool) = self.tool_windows.get(id) else { return };
        let side = arrangement::layout(cx).dock_side(&tool.name, tool.usual);
        self.dock_tool(id, placement_of(side), window, cx);
    }

    /// `Ctrl+duplo clique` on the tab.
    pub(super) fn toggle_floating(
        &mut self,
        id: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.tool_place(id, cx) {
            ToolPlace::Floating => self.dock_back(id, window, cx),
            _ => self.float_tool(id, None, window, cx),
        }
    }

    /// Takes a tool to a window of its own; `at` is where it was dropped, in the main window.
    pub(super) fn float_tool(
        &mut self,
        id: PanelId,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = self.tool_place(id, cx);
        if place == ToolPlace::Floating || !self.is_tool(id) {
            return;
        }
        let main = window.bounds();
        let corner = at.unwrap_or(point(px(FLOAT_OFFSET), px(FLOAT_OFFSET)));
        let origin = main.origin + corner;
        let dock = self.dock.read(cx);
        let length = match place {
            ToolPlace::Side(side) => dock.dock_size(placement_of(side)),
            _ => None,
        };
        let height = f32::from(main.size.height * 0.75).min(FLOAT_HEIGHT);
        let (width, height) = match (place, length) {
            (ToolPlace::Side(Side::Bottom), Some(length)) => (720., f32::from(length).max(280.)),
            (_, Some(length)) => (f32::from(length), height),
            (_, None) => (420., height),
        };
        let frame = Frame { x: origin.x.into(), y: origin.y.into(), width, height };
        self.take_out(id, window, cx);
        self.open_floating(id, frame, window, cx);
    }

    fn hide_tool(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        self.take_out(id, window, cx);
        self.dock_changed(window, cx);
        if let Some(active) = self.active() {
            use gpui_kit::Focusable as _;
            active.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    fn take_out(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        // While it is still in its place, to come back to it.
        self.remember_tools(cx);
        self.close_floating(id, cx);
        if let Some(tool) = self.tool_windows.get(id) {
            let remove = tool.remove.clone();
            self.dock.update(cx, |dock, cx| remove(dock, window, cx));
        }
    }

    fn close_floating(&mut self, id: PanelId, cx: &mut Context<Self>) {
        let Some(at) = self.tool_windows.floating.iter().position(|it| it.id == id) else { return };
        if let Some(window) = self.tool_windows.floating.remove(at).window {
            // It may be the one that asked for this.
            cx.defer(move |cx| {
                window.update(cx, |_, window, _| window.remove_window()).ok();
            });
        }
    }

    pub(super) fn close_all_floating(&mut self, cx: &mut App) {
        for floating in self.tool_windows.floating.drain(..) {
            if let Some(window) = floating.window {
                cx.defer(move |cx| {
                    window.update(cx, |_, window, _| window.remove_window()).ok();
                });
            }
        }
    }

    /// Opens the windows of the tools that were floating when the program closed.
    pub(super) fn restore_floating(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (name, frame) in arrangement::layout(cx).floating {
            if let Some(id) = self.tool_windows.by_name(&name).map(|tool| tool.id) {
                self.open_floating(id, frame, window, cx);
            }
        }
    }

    fn open_floating(
        &mut self,
        id: PanelId,
        frame: Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tool) = self.tool_windows.get(id) else { return };
        let handle = tool.handle.clone();
        self.tool_windows.floating.push(Floating { id, window: None, frame });
        let opening = floating::open(handle, frame, cx.weak_entity(), window.window_handle(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await;
            this.update_in(cx, |this, window, cx| {
                let floating = this.tool_windows.floating.iter_mut().find(|it| it.id == id);
                match (opened, floating) {
                    (Ok(handle), Some(floating)) => floating.window = Some(handle),
                    // It went back to its place before the window opened.
                    (Ok(handle), None) => {
                        handle.update(cx, |_, window, _| window.remove_window()).ok();
                    }
                    // The system refused: better docked than lost.
                    (Err(_), _) => this.dock_back(id, window, cx),
                }
            })
            .ok();
        })
        .detach();
        self.dock_changed(window, cx);
    }

    pub(super) fn floating_moved(
        &mut self,
        id: PanelId,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if let Some(floating) = self.tool_windows.floating.iter_mut().find(|it| it.id == id) {
            floating.frame = frame_of(bounds);
            self.remember_tools(cx);
        }
    }

    /// The user closed the window: the tool hides, and its command brings it back. A terminal has
    /// no such command and would keep running unseen, so it docks.
    pub(super) fn floating_closed(
        &mut self,
        id: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tool_place(id, cx) != ToolPlace::Floating {
            return;
        }
        self.remember_tools(cx);
        self.tool_windows.floating.retain(|it| it.id != id);
        if self.tool_windows.get(id).is_some_and(|tool| tool.name == super::TERMINAL) {
            return self.dock_back(id, window, cx);
        }
        self.dock_changed(window, cx);
    }

    /// Janela › Redefinir Layout da Janela.
    pub fn reset_window_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut layout = WindowLayout::default();
        arrangement::update(cx, |saved| {
            saved.reset();
            layout = saved.clone();
        });
        let is_first_day = |name: &str| TOOLS.iter().any(|(tool, _)| *tool == name);
        let open: Vec<_> = {
            let dock = self.dock.read(cx);
            let tools = self.tool_windows.tools.iter();
            tools
                .filter(|tool| self.tool_windows.place(tool.id, dock) != ToolPlace::Hidden)
                .cloned()
                .collect()
        };
        self.close_all_floating(cx);
        let tools = &self.tool_windows;
        self.dock.update(cx, |dock, cx| {
            for tool in &open {
                (tool.remove)(dock, window, cx);
            }
            tools.arrange(&layout, dock, window, cx);
            // The ones created on demand that were open go to their usual side.
            for tool in open.iter().filter(|tool| !is_first_day(&tool.name)) {
                let placement = placement_of(tool.usual);
                dock.add_panel_view(tool.handle.clone(), placement, None, window, cx);
            }
            for name in ["explorer", "output"] {
                if let Some(tool) = tools.by_name(name) {
                    dock.select_panel(tool.id, window, cx);
                }
            }
        });
        self.dock_changed(window, cx);
    }

    /// Sides left with nothing go away, and where everything is gets saved.
    pub(super) fn dock_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dock.update(cx, |dock, cx| {
            for placement in Side::ALL.map(placement_of) {
                if dock.has_dock(placement) && dock.is_empty(placement, cx) {
                    dock.remove_dock(placement, window, cx);
                }
            }
        });
        self.remember_tools(cx);
        cx.notify();
    }

    fn remember_tools(&self, cx: &mut Context<Self>) {
        let unit = f32::from(ui_px(1., cx));
        let dock = self.dock.read(cx);
        let tools = &self.tool_windows;
        let sides = Side::ALL.map(|side| {
            let placement = placement_of(side);
            let root = dock.layout(placement).and_then(|tree| tools.node(tree.root()));
            let size = dock.dock_size(placement).map(|size| f32::from(size) / unit);
            (side, root, size, dock.is_dock_open(placement))
        });
        let places: HashMap<_, _> = tools
            .tools
            .iter()
            .map(|tool| (tool.name.clone(), tools.place(tool.id, dock)))
            .collect();
        let frames: HashMap<_, _> = tools
            .floating
            .iter()
            .filter_map(|it| Some((tools.get(it.id)?.name.clone(), it.frame)))
            .collect();
        arrangement::update(cx, |layout| {
            for (side, root, size, open) in sides {
                let saved = layout.side_mut(side);
                // A side with nothing keeps its size for when something goes back there.
                if root.is_some() {
                    saved.open = open;
                    saved.size = size.unwrap_or(saved.size);
                }
                saved.root = root;
            }
            layout.floating.clear();
            layout.documents.clear();
            for (name, place) in places {
                let name = name.to_string();
                let home = match place {
                    ToolPlace::Side(side) => {
                        layout.sides.insert(name.clone(), side);
                        Home::Side(side)
                    }
                    ToolPlace::Document => {
                        layout.documents.insert(name.clone());
                        Home::Document
                    }
                    ToolPlace::Floating => {
                        let Some(frame) = frames.get(name.as_str()) else { continue };
                        layout.floating.insert(name.clone(), *frame);
                        Home::Floating(*frame)
                    }
                    ToolPlace::Hidden => continue,
                };
                layout.homes.insert(name, home);
            }
        });
    }

    /// Puts back among the documents the tools that were there, after the documents were replaced.
    pub(super) fn restore_document_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for name in arrangement::layout(cx).documents {
            let Some(tool) = self.tool_windows.by_name(&name) else { continue };
            if self.tool_place(tool.id, cx) == ToolPlace::Hidden {
                let handle = tool.handle.clone();
                self.dock.update(cx, |dock, cx| {
                    dock.add_panel_view(handle, DockPlacement::Center, None, window, cx);
                });
            }
        }
    }
}

pub(super) fn frame_of(bounds: Bounds<Pixels>) -> Frame {
    Frame {
        x: bounds.origin.x.into(),
        y: bounds.origin.y.into(),
        width: bounds.size.width.into(),
        height: bounds.size.height.into(),
    }
}

pub(super) fn bounds_of(frame: Frame) -> Bounds<Pixels> {
    Bounds::new(point(px(frame.x), px(frame.y)), size(px(frame.width), px(frame.height)))
}

/// The name on the tab of a tool; `None` for the ones that draw their own title.
pub(super) fn title_of(handle: &Arc<dyn BasePanelView>, cx: &App) -> Option<SharedString> {
    PanelHandle::of(handle).and_then(|handle| handle.tab_name(cx))
}
