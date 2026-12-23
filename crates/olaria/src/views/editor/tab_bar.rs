//! The tab bar of the document groups, drawn by Olaria as in Visual Studio: pinned tabs on the
//! left, the preview tab on the right in italics, tabs on several rows or down the side, and the
//! tab's own menu. The tool windows have the bar of [`super::tool_bar`].

use std::{cell::Cell, path::PathBuf, rc::Rc, sync::Arc};

use gpui_kit::base::ResizeHandleContext;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, Entity, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    WeakEntity, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{
            BasePanelView, DockArea, DockAreaRenderer, DockContext, DockPlacement, DockSkin,
            DragPanel, DropIndicator, NodeId, PaneRef, PanelHandle, PanelId, PanelState,
            TabGroupContext, TabGroupRenderer,
        },
        h_flex,
        menu::ContextMenuExt as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::config::settings::{CloseButton, TabPlacement, TabSettings};

use super::{
    ApiBrowser, DiffPanel, DocumentPanel, EditorView, MergePanel, PackagesPanel,
    SolutionPackagesPanel,
    tab_menu::{TabCommand, TabMenuState, fill_tab_menu},
    tool_bar::{ToolBar, fill_tool_menu},
    view_panel::DocumentViewPanel,
};
use crate::views::{editorconfig::EditorConfigPanel, project_properties::ProjectPropertiesPanel};
use crate::{
    assets::AppIcon,
    theme::{accents, ui},
};

/// Width of the tab list when the tabs are on the side.
pub const SIDE_TABS_WIDTH: f32 = 200.;

/// The dock's appearance: the GPUI Kit's, with Olaria's tab bar in the document groups.
pub struct DocumentSkin {
    pub(super) inner: Rc<DockSkin>,
    pub(super) area: WeakEntity<DockArea>,
    pub(super) editor: WeakEntity<EditorView>,
    pub(super) tabs: Rc<Cell<TabSettings>>,
}

impl DockAreaRenderer for DocumentSkin {
    fn frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.frame(window, cx)
    }

    fn split_frame(
        &self,
        node: NodeId,
        axis: gpui_kit::Axis,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        self.inner.split_frame(node, axis, window, cx)
    }

    fn center_frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.center_frame(window, cx)
    }

    fn render_split_handle(
        &self,
        handle: &ResizeHandleContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.inner.render_split_handle(handle, window, cx)
    }

    fn closed_dock_extent(&self, placement: DockPlacement) -> Pixels {
        self.inner.closed_dock_extent(placement)
    }

    fn render_dock(
        &self,
        dock: &DockContext,
        content: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.inner.render_dock(dock, content, window, cx)
    }

    fn build_placeholder(
        &self,
        state: &PanelState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<dyn BasePanelView>> {
        self.inner.build_placeholder(state, window, cx)
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(DocumentTabs {
            inner: self.inner.tab_group_renderer(),
            area: self.area.clone(),
            editor: self.editor.clone(),
            tabs: self.tabs.clone(),
        })
    }
}

struct DocumentTabs {
    inner: Rc<dyn TabGroupRenderer>,
    area: WeakEntity<DockArea>,
    editor: WeakEntity<EditorView>,
    tabs: Rc<Cell<TabSettings>>,
}

/// What a tab shows.
#[derive(Clone)]
pub(super) struct TabInfo {
    pub id: PanelId,
    pub title: SharedString,
    pub path: Option<PathBuf>,
    pub pinned: bool,
    pub preview: bool,
    pub dirty: bool,
    pub split: bool,
    pub project: Option<usize>,
    /// Neither a document nor one of its views, like the diff tab.
    pub other: bool,
    pub closable: bool,
    /// A tool window that was docked among the documents.
    pub tool: bool,
}

impl TabInfo {
    pub(super) fn of(panel: &Arc<dyn BasePanelView>, cx: &App) -> Self {
        let id = panel.panel_id(cx);
        let view = panel.view();
        if let Ok(document) = view.clone().downcast::<DocumentPanel>() {
            let document = document.read(cx);
            let tab = document.tab();
            return Self {
                id,
                title: document.title(),
                path: Some(document.document().path().to_path_buf()),
                pinned: tab.pinned,
                preview: tab.preview,
                dirty: document.is_dirty(),
                split: document.is_split(),
                project: tab.project,
                other: false,
                closable: true,
                tool: false,
            };
        }
        if let Ok(view) = view.downcast::<DocumentViewPanel>() {
            let view = view.read(cx);
            let source = view.source().read(cx);
            return Self {
                id,
                title: view.title(cx),
                path: Some(source.document().path().to_path_buf()),
                pinned: view.pinned,
                preview: false,
                dirty: source.is_dirty(),
                split: false,
                project: source.tab().project,
                other: false,
                closable: true,
                tool: false,
            };
        }
        let title = PanelHandle::of(panel)
            .and_then(|handle| handle.tab_name(cx))
            .unwrap_or_else(|| panel.panel_name(cx).into());
        Self {
            id,
            title,
            path: None,
            pinned: false,
            preview: false,
            dirty: panel
                .view()
                .downcast::<MergePanel>()
                .is_ok_and(|merge| merge.read(cx).is_changed()),
            split: false,
            project: None,
            other: true,
            // These answer that the dock must not close them by itself; the editor does.
            closable: panel.closable(cx) || is_tool_tab(&panel.view()),
            tool: false,
        }
    }
}

/// The tabs that [`EditorView::close_other_panel`] closes.
fn is_tool_tab(view: &gpui_kit::AnyView) -> bool {
    view.clone().downcast::<DiffPanel>().is_ok()
        || view.clone().downcast::<MergePanel>().is_ok()
        || view.clone().downcast::<PackagesPanel>().is_ok()
        || view.clone().downcast::<SolutionPackagesPanel>().is_ok()
        || view.clone().downcast::<ProjectPropertiesPanel>().is_ok()
        || view.clone().downcast::<EditorConfigPanel>().is_ok()
        || view.clone().downcast::<ApiBrowser>().is_ok()
}

impl DocumentTabs {
    /// Whether the group is in the editor area, where the documents are.
    fn is_documents(&self, group: &TabGroupContext, cx: &App) -> bool {
        self.area.upgrade().is_some_and(|area| {
            let area = area.read(cx);
            area.layout(DockPlacement::Center)
                .is_some_and(|tree| tree.find_node(group.node()).is_some())
        })
    }

    /// The side a group of tools is at, and whether it is the first one there.
    fn place(&self, group: &TabGroupContext, cx: &App) -> (DockPlacement, bool) {
        let Some(area) = self.area.upgrade() else { return (DockPlacement::Right, false) };
        let area = area.read(cx);
        for placement in [DockPlacement::Left, DockPlacement::Right, DockPlacement::Bottom] {
            let Some(tree) = area.layout(placement) else { continue };
            if tree.find_node(group.node()).is_some() {
                let mut first = None;
                tree.root().walk(&mut |node| {
                    if matches!(node.kind(), PaneRef::Tabs { .. }) {
                        first.get_or_insert(node.id());
                    }
                });
                return (placement, first == Some(group.node()));
            }
        }
        (DockPlacement::Right, false)
    }

    fn side(&self, group: &TabGroupContext, cx: &App) -> Option<TabPlacement> {
        let placement = self.tabs.get().placement;
        (placement != TabPlacement::Top
            && self.is_documents(group, cx)
            && !group.panels().is_empty())
        .then_some(placement)
    }
}

impl TabGroupRenderer for DocumentTabs {
    fn frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.frame(group, window, cx).relative()
    }

    fn content_frame(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let frame = self.inner.content_frame(group, window, cx);
        match self.side(group, cx) {
            Some(TabPlacement::Left) => frame.pl(ui(SIDE_TABS_WIDTH)),
            Some(TabPlacement::Right) => frame.pr(ui(SIDE_TABS_WIDTH)),
            _ => frame,
        }
    }

    fn render_tab_bar(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if group.panels().is_empty() {
            return self.inner.render_tab_bar(group, window, cx);
        }
        if !self.is_documents(group, cx) {
            let (placement, is_first) = self.place(group, cx);
            let (group, editor) = (Rc::new(group.clone()), self.editor.clone());
            return ToolBar { group, editor, placement, is_first }.render(window, cx);
        }
        let settings = self.tabs.get();
        let mut tabs: Vec<_> = group.panels().iter().map(|panel| TabInfo::of(panel, cx)).collect();
        if let Some(editor) = self.editor.upgrade() {
            for tab in &mut tabs {
                tab.tool = editor.read(cx).is_tool(tab.id);
                tab.closable |= tab.tool;
            }
        }
        let bar =
            Bar { group: Rc::new(group.clone()), tabs, settings, editor: self.editor.clone() };
        bar.render(cx)
    }

    fn render_active_panel(
        &self,
        panel: gpui_kit::AnyView,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.inner.render_active_panel(panel, group, window, cx)
    }

    fn render_drop_indicator(
        &self,
        indicator: DropIndicator,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        // The pointer is over a guide, which shows its own place.
        let is_guided = |editor: Entity<EditorView>| editor.read(cx).tool_windows.target.is_some();
        if self.editor.upgrade().is_some_and(is_guided) {
            return None;
        }
        self.inner.render_drop_indicator(indicator, window, cx)
    }

    fn render_empty(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.inner.render_empty(group, window, cx)
    }
}

/// One group's bar, for one frame.
struct Bar {
    group: Rc<TabGroupContext>,
    tabs: Vec<TabInfo>,
    settings: TabSettings,
    editor: WeakEntity<EditorView>,
}

/// What follows the pointer while a tab is dragged.
pub(super) struct TabDragPreview(pub SharedString);

impl Render for TabDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .bg(cx.theme().tab_active)
            .opacity(0.8)
            .child(self.0.clone())
    }
}

impl Bar {
    fn render(self, cx: &mut App) -> AnyElement {
        let vertical = self.settings.placement != TabPlacement::Top;
        let shown = self.group.active_ix();
        let (pinned_ixs, other_ixs): (Vec<usize>, Vec<usize>) =
            (0..self.tabs.len()).partition(|ix| self.tabs[*ix].pinned);
        let has_pinned = !pinned_ixs.is_empty();
        let pinned: Vec<_> =
            pinned_ixs.into_iter().map(|ix| self.tab(ix, ix == shown, vertical, cx)).collect();
        let mut others: Vec<_> = Vec::new();
        let mut preview = None;
        for ix in other_ixs {
            let tab = self.tab(ix, ix == shown, vertical, cx);
            match self.tabs[ix].preview && !vertical {
                true => preview = Some(tab),
                false => others.push(tab),
            }
        }
        let border = cx.theme().border;
        let background = cx.theme().tab_bar;
        if vertical {
            let list = v_flex()
                .id("document-tabs")
                .absolute()
                .top_0()
                .bottom_0()
                .w(ui(SIDE_TABS_WIDTH))
                .overflow_y_scroll()
                .bg(background)
                .border_color(border)
                .map(|list| match self.settings.placement {
                    TabPlacement::Right => list.right_0().border_l_1(),
                    _ => list.left_0().border_r_1(),
                })
                .children(pinned)
                .when(has_pinned, |list| list.child(div().h(ui(1.)).mx_2().my_1().bg(border)))
                .children(others)
                .child(self.drop_space("document-tabs-end"));
            return list.into_any_element();
        }
        let row = |id: &'static str| {
            let row = h_flex().id(id).w_full().bg(background).border_b_1().border_color(border);
            match self.settings.multi_row {
                true => row.flex_wrap(),
                false => row.overflow_x_scroll(),
            }
        };
        let separate = self.settings.pinned_row && has_pinned;
        let space = self.drop_space("document-tabs-end");
        let mut bars = v_flex().w_full().flex_none();
        if separate {
            bars = bars.child(row("pinned-tabs").children(pinned));
            bars = bars.child(row("document-tabs").children(others).child(space).children(preview));
        } else {
            let divider = has_pinned
                .then(|| div().flex_none().w(ui(2.)).h(ui(20.)).bg(accents(cx).clay.opacity(0.4)));
            bars = bars.child(
                row("document-tabs")
                    .children(pinned)
                    .children(divider)
                    .children(others)
                    .child(space)
                    .children(preview),
            );
        }
        bars.into_any_element()
    }

    /// The empty end of the bar: a drop there puts the tab last.
    fn drop_space(&self, id: &'static str) -> impl IntoElement + use<> {
        let group = self.group.clone();
        let count = self.tabs.len();
        div()
            .id(id)
            .flex_1()
            .min_w(ui(32.))
            .min_h(ui(28.))
            .self_stretch()
            .drag_over::<DragPanel>(|this, _, _, cx| this.bg(cx.theme().drop_target))
            .on_drop(move |drag: &DragPanel, window, cx| {
                let ix = (drag.source() == group.node()).then(|| count.saturating_sub(1));
                group.drop_panel(drag.clone(), ix, true, window, cx);
            })
    }

    fn command(
        &self,
        id: PanelId,
        command: TabCommand,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let editor = self.editor.clone();
        move |window, cx| {
            editor.update(cx, |editor, cx| editor.tab_command(id, command, window, cx)).ok();
        }
    }

    fn tab(&self, ix: usize, active: bool, vertical: bool, cx: &mut App) -> AnyElement {
        let tab = self.tabs[ix].clone();
        let group = self.group.clone();
        let theme = cx.theme();
        let foreground = match active {
            true => theme.tab_active_foreground,
            false => theme.tab_foreground,
        };
        let hover_only = self.settings.close_button == CloseButton::OnHover;
        let project_color = (self.settings.color_by_project && !tab.other)
            .then(|| project_color(tab.project, cx))
            .flatten();
        let name = tab.title.clone();
        let close = self.command(tab.id, TabCommand::Close);
        let promote = self.command(tab.id, TabCommand::Promote);
        let promote_on_drag = self.command(tab.id, TabCommand::Promote);
        let menu_state = TabMenuState {
            name: tab.title.to_string(),
            pinned: tab.pinned,
            has_path: tab.path.is_some(),
            dirty: tab.dirty,
            is_split: tab.split,
            groups: self.groups(cx),
            tabs: self.tabs.len(),
            ix,
        };
        let editor = self.editor.clone();
        let drag = group.is_draggable().then(|| group.drag_panel(ix, cx)).flatten();
        let pin = (tab.pinned || !tab.other).then(|| {
            let (icon, label) = match tab.pinned {
                true => (AppIcon::Pin, format!("Desafixar {name}")),
                false => (AppIcon::Pin, format!("Fixar {name}")),
            };
            let toggle = self.command(tab.id, TabCommand::TogglePin);
            Button::new(("pin-tab", tab.id.as_u64()))
                .ghost()
                .xsmall()
                .icon(Icon::new(icon).size(ui(12.)).text_color(match tab.pinned {
                    true => accents(cx).clay,
                    false => theme.muted_foreground,
                }))
                .tooltip(match tab.pinned {
                    true => "Desafixar aba",
                    false => "Fixar aba",
                })
                .accessibility_label(label)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    toggle(window, cx);
                })
        });
        let close_button = tab.closable.then(|| {
            let label = match tab.dirty {
                true => format!("Fechar {name}, com alterações não salvas"),
                false => format!("Fechar {name}"),
            };
            Button::new(("close-tab", tab.id.as_u64()))
                .ghost()
                .xsmall()
                .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                .tooltip("Fechar (Ctrl+F4)")
                .accessibility_label(label)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    close(window, cx);
                })
        });
        let hover_group: SharedString = format!("doc-tab-{}", tab.id.as_u64()).into();
        let select_group = group.clone();
        let activate = self.command(tab.id, TabCommand::Activate);
        let close_middle = self.command(tab.id, TabCommand::Close);
        let drop_group = group.clone();
        h_flex()
            .id(("doc-tab", tab.id.as_u64()))
            .role(Role::Tab)
            .aria_label(name.clone())
            .group(hover_group.clone())
            .flex_none()
            .h(ui(30.))
            .gap_1()
            .pl(ui(10.))
            .pr(ui(4.))
            .text_size(ui(13.))
            .text_color(foreground)
            .when(vertical, |row| row.w_full())
            .map(|row| match vertical {
                true => row,
                false => row.border_r_1().border_color(theme.border),
            })
            .when(active, |row| {
                let accent = theme.primary;
                let row = row.bg(theme.tab_active);
                match vertical {
                    true => row.border_l_2().border_color(accent),
                    false => row.border_t_2().border_color(accent),
                }
            })
            .when_some(project_color, |row, color| row.border_b_2().border_color(color))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                select_group.select_tab(ix, window, cx);
                activate(window, cx);
            })
            .on_click(move |event: &ClickEvent, window, cx| {
                // As in Visual Studio, a double click keeps the preview tab.
                if event.click_count() == 2 {
                    promote(window, cx);
                }
            })
            .on_aux_click(move |event: &ClickEvent, window, cx| {
                if event.is_middle_click() {
                    cx.stop_propagation();
                    close_middle(window, cx);
                }
            })
            .when_some(drag, |row, drag| {
                let (title, dragging) = (tab.title.clone(), self.editor.clone());
                row.on_drag(drag, move |drag, offset, window, cx| {
                    cx.stop_propagation();
                    drag.set_drag_offset(offset);
                    dragging.update(cx, |editor, cx| editor.start_dragging(tab.id, cx)).ok();
                    // Moving the preview tab keeps it, as in Visual Studio.
                    promote_on_drag(window, cx);
                    let title = title.clone();
                    cx.new(|_| TabDragPreview(title))
                })
            })
            .drag_over::<DragPanel>(|this, _, _, cx| {
                this.border_l_2().border_color(cx.theme().drag_border)
            })
            .on_drop(move |drag: &DragPanel, window, cx| {
                drop_group.drop_panel(drag.clone(), Some(ix), true, window, cx);
            })
            .child(
                div()
                    .when(vertical, |label| label.flex_1().min_w_0())
                    .truncate()
                    .when(tab.preview, |label| label.italic())
                    .child(name),
            )
            .when(tab.dirty, |row| {
                row.child(div().flex_none().size(ui(7.)).rounded_full().bg(theme.primary))
            })
            .map(|row| match (pin, tab.pinned) {
                (Some(pin), true) => row.child(pin),
                // The pin of an unpinned tab shows when the pointer is over it, as in VS.
                (Some(pin), false) => row.child(
                    div()
                        .invisible()
                        .group_hover(hover_group.clone(), |this| this.visible())
                        .child(pin),
                ),
                (None, _) => row,
            })
            .map(|row| match (close_button, hover_only && !active) {
                (Some(button), false) => row.child(button),
                (Some(button), true) => row.child(
                    div().invisible().group_hover(hover_group, |this| this.visible()).child(button),
                ),
                (None, _) => row,
            })
            .test_support()
            .context_menu(move |menu, window, cx| match tab.tool {
                true => fill_tool_menu(menu, tab.id, &editor, cx),
                false => fill_tab_menu(menu, &menu_state, &editor, tab.id, window, cx),
            })
            .into_any_element()
    }

    /// How many document groups there are, for the "Mover para…" items.
    fn groups(&self, cx: &App) -> usize {
        self.editor.upgrade().map(|editor| editor.read(cx).group_count(cx)).unwrap_or(1)
    }
}

/// One color per project, from the accent colors.
fn project_color(project: Option<usize>, cx: &App) -> Option<Hsla> {
    let colors = accents(cx);
    let palette = [colors.blue, colors.olive, colors.amber, colors.teal, colors.clay];
    project.map(|project| palette[project % palette.len()])
}
