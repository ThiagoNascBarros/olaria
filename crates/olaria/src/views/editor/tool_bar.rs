//! The tabs of the tool windows. Unlike the GPUI Kit's, every tab can leave its side, even the last
//! one, and has the menu that says where it goes.

use std::{rc::Rc, sync::Arc};

use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, InteractiveElement as _, IntoElement,
    MouseButton, MouseUpEvent, ParentElement as _, Role, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, WeakEntity, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanelView, DockPlacement, DragPanel, PanelHandle, PanelId, TabGroupContext},
        h_flex,
        menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
        tooltip::Tooltip,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::config::window_layout::Side;

use super::{
    EditorView,
    tab_bar::TabDragPreview,
    tool_windows::{ToolCommand, ToolPlace, placement_of, title_of},
};
use crate::{
    assets::AppIcon,
    theme::{accents, ui, ui_px},
    views::arrangement,
};

/// One group's bar, for one frame.
pub(super) struct ToolBar {
    pub group: Rc<TabGroupContext>,
    pub editor: WeakEntity<EditorView>,
    /// The side it is at.
    pub placement: DockPlacement,
    /// It is the first of its side, where the button to collapse it goes.
    pub is_first: bool,
}

/// "Flutuar", "Encaixar" and "Ocultar", as in Visual Studio.
pub(super) fn fill_tool_menu(
    menu: PopupMenu,
    id: PanelId,
    editor: &WeakEntity<EditorView>,
    cx: &App,
) -> PopupMenu {
    let Some(view) = editor.upgrade() else { return menu };
    let place = view.read(cx).tool_place(id, cx);
    let color = accents(cx).blue;
    let item = |label: &'static str, icon: AppIcon, command: ToolCommand, is_here: bool| {
        let editor = editor.clone();
        PopupMenuItem::new(label).icon(Icon::new(icon).text_color(color)).checked(is_here).on_click(
            move |_, window, cx| {
                editor.update(cx, |it, cx| it.tool_command(id, command, window, cx)).ok();
            },
        )
    };
    let dock = |label, icon, side| {
        item(label, icon, ToolCommand::Dock(side), place == ToolPlace::Side(side))
    };
    let document = place == ToolPlace::Document;
    menu.item(item("Flutuar", AppIcon::WindowNew, ToolCommand::Float, false))
        .separator()
        .item(dock("Encaixar à esquerda", AppIcon::PanelLeft, Side::Left))
        .item(dock("Encaixar à direita", AppIcon::PanelRight, Side::Right))
        .item(dock("Encaixar embaixo", AppIcon::PanelBottom, Side::Bottom))
        .item(item("Encaixar como documento", AppIcon::Tabs, ToolCommand::DockAsDocument, document))
        .separator()
        .item(item("Ocultar", AppIcon::Dismiss, ToolCommand::Hide, false))
}

impl ToolBar {
    pub fn render(self, window: &mut Window, cx: &mut App) -> AnyElement {
        let tabs: Vec<_> =
            (0..self.group.panels().len()).map(|ix| self.tab(ix, window, cx)).collect();
        let is_collapsed = self.group.is_collapsed();
        let shown = self.group.active_panel().cloned().filter(|_| !is_collapsed);
        let buttons = shown
            .as_ref()
            .and_then(PanelHandle::of)
            .and_then(|panel| panel.toolbar_buttons(window, cx))
            .unwrap_or_default();
        let border = cx.theme().border;
        let menu = shown.map(|panel| {
            let (id, editor) = (panel.panel_id(cx), self.editor.clone());
            Button::new("tool-place")
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::ChevronDown))
                .tooltip("Posição da janela")
                .accessibility_label(match title_of(&panel, cx) {
                    Some(title) => format!("Posição de {title}"),
                    None => "Posição da janela".into(),
                })
                .dropdown_menu(move |menu, _, cx| fill_tool_menu(menu, id, &editor, cx))
        });
        h_flex()
            .id("tool-tabs")
            .flex_none()
            .w_full()
            .h(ui(31.))
            .overflow_hidden()
            .bg(cx.theme().tab_bar)
            .border_b_1()
            .border_color(border)
            .children(self.collapse_button(cx))
            .child(
                // With no room even for the shortest names, the wheel reaches the rest.
                h_flex()
                    .id("tool-tabs-strip")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .children(tabs)
                    .child(self.drop_space()),
            )
            .child(
                h_flex()
                    .flex_none()
                    .px_1()
                    .gap_0p5()
                    .children(buttons.into_iter().map(|button| button.xsmall().ghost()))
                    .children(menu),
            )
            .into_any_element()
    }

    /// Only the bottom keeps its tabs on screen while it is closed.
    fn collapse_button(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        if self.placement != DockPlacement::Bottom || !self.is_first {
            return None;
        }
        let editor = self.editor.clone();
        let is_collapsed = self.group.is_collapsed();
        Some(
            h_flex()
                .flex_none()
                .h_full()
                .px_2()
                .border_r_1()
                .border_color(cx.theme().border)
                .child(
                    Button::new("collapse-tools")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AppIcon::PanelBottom))
                        .tooltip(if is_collapsed { "Expandir" } else { "Recolher" })
                        .accessibility_label("Recolher ou expandir o painel de baixo")
                        .on_click(move |_, window, cx| {
                            let toggle = |editor: &mut EditorView, cx: &mut Context<EditorView>| {
                                editor.toggle_dock(DockPlacement::Bottom, window, cx);
                            };
                            editor.update(cx, toggle).ok();
                        }),
                ),
        )
    }

    /// The empty end of the bar: a drop there puts the tab last.
    fn drop_space(&self) -> impl IntoElement + use<> {
        let group = self.group.clone();
        let count = group.panels().len();
        div()
            .id("tool-tabs-end")
            .flex_1()
            .min_w(ui(16.))
            .self_stretch()
            .drag_over::<DragPanel>(|this, _, _, cx| this.bg(cx.theme().drop_target))
            .on_drop(move |drag: &DragPanel, window, cx| {
                let ix = (drag.source() == group.node()).then(|| count.saturating_sub(1));
                group.drop_panel(drag.clone(), ix, true, window, cx);
            })
    }

    fn tab(&self, ix: usize, window: &mut Window, cx: &mut App) -> AnyElement {
        let panel: &Arc<dyn BasePanelView> = &self.group.panels()[ix];
        let id = panel.panel_id(cx);
        let title = title_of(panel, cx);
        let label = match (&title, PanelHandle::of(panel)) {
            (Some(title), _) => div().truncate().child(title.clone()).into_any_element(),
            (None, Some(panel)) => panel.title(window, cx),
            (None, None) => div().child(panel.panel_name(cx)).into_any_element(),
        };
        let group = self.group.clone();
        let is_collapsed = group.is_collapsed();
        let is_active = !is_collapsed && ix == group.active_ix();
        let theme = cx.theme();
        let (select, opening) = (group.clone(), self.editor.clone());
        let placement = self.placement;
        let floating = self.editor.clone();
        let drag = (!is_collapsed).then(|| group.drag_panel(ix, cx)).flatten();
        let preview = title.clone().unwrap_or_else(|| panel.panel_name(cx).into());
        let (dragging, menu_editor) = (self.editor.clone(), self.editor.clone());
        h_flex()
            .id(("tool-tab", id.as_u64()))
            .role(Role::Tab)
            .when_some(title, |tab, title| {
                tab.aria_label(title.clone())
                    .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
            })
            .h_full()
            // The one in use is the last to be cut.
            .flex_shrink(if is_active { 0.1 } else { 1. })
            .min_w(ui(64.))
            .justify_center()
            .overflow_hidden()
            .px(ui(11.))
            .text_size(ui(13.))
            .border_r_1()
            .border_color(theme.border)
            .text_color(match is_active {
                true => theme.tab_active_foreground,
                false => theme.tab_foreground,
            })
            .when(is_active, |tab| tab.bg(theme.tab_active))
            .on_click(move |event: &ClickEvent, window, cx| {
                if event.click_count() == 2 && event.modifiers().control {
                    let toggle = |editor: &mut EditorView, cx: &mut Context<EditorView>| {
                        editor.toggle_floating(id, window, cx);
                    };
                    floating.update(cx, toggle).ok();
                    return;
                }
                select.select_tab(ix, window, cx);
                if is_collapsed {
                    let toggle = |editor: &mut EditorView, cx: &mut Context<EditorView>| {
                        editor.toggle_dock(placement, window, cx);
                    };
                    opening.update(cx, toggle).ok();
                }
            })
            .when_some(drag, |tab, drag| {
                tab.on_drag(drag, move |drag, offset, _, cx| {
                    cx.stop_propagation();
                    drag.set_drag_offset(offset);
                    dragging.update(cx, |editor, cx| editor.start_dragging(id, cx)).ok();
                    let title = preview.clone();
                    cx.new(|_| TabDragPreview(title))
                })
            })
            .when(!is_collapsed, |tab| {
                tab.drag_over::<DragPanel>(|tab, _, _, cx| {
                    tab.border_l_2().border_color(cx.theme().drag_border)
                })
                .on_drop(move |drag: &DragPanel, window, cx| {
                    group.drop_panel(drag.clone(), Some(ix), true, window, cx);
                })
            })
            .child(label)
            .test_support()
            .context_menu(move |menu, _, cx| fill_tool_menu(menu, id, &menu_editor, cx))
            .into_any_element()
    }
}

impl EditorView {
    pub(super) fn start_dragging(&mut self, id: PanelId, cx: &mut Context<Self>) {
        if self.is_tool(id) {
            self.tool_windows.dragging = Some(id);
            self.tool_windows.target = None;
            cx.notify();
        }
    }

    /// The dock, with the places a tool can go to while one is dragged.
    pub(super) fn render_dock(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        if !cx.has_active_drag() {
            self.tool_windows.dragging = None;
            self.tool_windows.target = None;
        }
        let is_dragging = self.tool_windows.dragging.is_some();
        div()
            .id("dock")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .px_2()
            .child(self.dock.clone())
            .when(is_dragging, |dock| {
                dock.on_mouse_up_out(MouseButton::Left, cx.listener(Self::drop_outside))
                    .children(self.render_target(cx))
                    .children(Side::ALL.map(|side| self.render_guide(side, cx)))
            })
    }

    /// Letting go of a tool outside of the window gives it one of its own.
    fn drop_outside(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let inside = gpui_kit::Bounds::new(Default::default(), window.viewport_size());
        if inside.contains(&event.position) || !cx.has_active_drag() {
            return;
        }
        if let Some(id) = self.tool_windows.dragging.take() {
            cx.stop_active_drag(window);
            self.float_tool(id, Some(event.position), window, cx);
        }
    }

    /// The shadow over the place where the tool would be.
    fn render_target(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let side = self.tool_windows.target?;
        let dock = self.dock.read(cx);
        let length = |side: Side| {
            let placement = placement_of(side);
            dock.dock_size(placement).filter(|_| dock.is_dock_open(placement))
        };
        let size =
            length(side).unwrap_or_else(|| ui_px(arrangement::layout(cx).side(side).size, cx));
        let color = cx.theme().primary;
        let shadow = div().absolute().bg(color.opacity(0.18)).border_2().border_color(color);
        Some(match side {
            Side::Left => shadow.left_2().top_0().bottom_0().w(size),
            Side::Right => shadow.right_2().top_0().bottom_0().w(size),
            Side::Bottom => shadow
                .bottom_0()
                .left(length(Side::Left).unwrap_or_default() + ui_px(8., cx))
                .right(length(Side::Right).unwrap_or_default() + ui_px(8., cx))
                .h(size),
        })
    }

    fn render_guide(&self, side: Side, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (id, label, icon) = match side {
            Side::Left => ("dock-left", "Soltar à esquerda", AppIcon::PanelLeft),
            Side::Right => ("dock-right", "Soltar à direita", AppIcon::PanelRight),
            Side::Bottom => ("dock-bottom", "Soltar embaixo", AppIcon::PanelBottom),
        };
        let theme = cx.theme();
        let is_target = self.tool_windows.target == Some(side);
        let guide = div()
            .id(id)
            .aria_label(label)
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .size(ui(44.))
            .rounded(theme.radius)
            .border_1()
            .border_color(if is_target { theme.primary } else { theme.border })
            .bg(theme.popover)
            .shadow_md()
            .child(Icon::new(icon).size(ui(22.)).text_color(theme.primary))
            .on_drag_move(cx.listener(
                move |this, event: &gpui_kit::DragMoveEvent<DragPanel>, _, cx| {
                    let is_over = event.bounds.contains(&event.event.position);
                    let tools = &mut this.tool_windows;
                    match (is_over, tools.target == Some(side)) {
                        (true, false) => tools.target = Some(side),
                        (false, true) => tools.target = None,
                        _ => return,
                    }
                    cx.notify();
                },
            ))
            .on_drop(cx.listener(move |this, drag: &DragPanel, window, cx| {
                this.tool_windows.dragging = None;
                this.tool_windows.target = None;
                this.tool_command(drag.panel(), ToolCommand::Dock(side), window, cx);
            }))
            .test_support();
        let place = div().absolute().flex().items_center().justify_center();
        match side {
            Side::Left => place.left(ui(20.)).top_0().bottom_0(),
            Side::Right => place.right(ui(20.)).top_0().bottom_0(),
            Side::Bottom => place.bottom(ui(12.)).left_0().right_0(),
        }
        .child(guide)
    }
}
