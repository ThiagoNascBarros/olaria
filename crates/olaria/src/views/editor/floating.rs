//! A tool in a window of its own. The window belongs to the main one: it stays above it and closes
//! with it.

use std::sync::Arc;

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement,
    KeystrokeEvent, ParentElement as _, Render, Result, Styled as _, Subscription, Task,
    WeakEntity, Window, WindowBounds, WindowDecorations, WindowKind, WindowOptions,
    component::{
        ActiveTheme as _, Icon, Sizable as _, TitleBar,
        button::{Button, ButtonVariants as _},
        dock::{BasePanelView, PanelHandle, PanelId},
        h_flex, v_flex,
    },
    div, px, size,
};
use olaria_core::config::window_layout::Frame;

use super::{
    EditorView,
    tool_windows::{bounds_of, title_of},
};
use crate::{actions::ToggleExternalCode, assets::AppIcon, theme::ui};

pub(super) struct FloatingTool {
    id: PanelId,
    handle: Arc<dyn BasePanelView>,
    editor: WeakEntity<EditorView>,
    main: AnyWindowHandle,
    _subscriptions: [Subscription; 4],
}

/// Opens the window of a tool, which is already out of the dock.
pub(super) fn open(
    handle: Arc<dyn BasePanelView>,
    frame: Frame,
    editor: WeakEntity<EditorView>,
    main: AnyWindowHandle,
    cx: &mut App,
) -> Task<Result<AnyWindowHandle>> {
    let wanted = bounds_of(frame);
    // The screen where it was may be gone.
    let is_visible = cx.displays().iter().any(|display| display.bounds().intersects(&wanted));
    let bounds = match is_visible {
        true => wanted,
        false => Bounds::centered(None, wanted.size, cx),
    };
    let title = title_of(&handle, cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(240.), px(160.))),
        window_decorations: Some(WindowDecorations::Client),
        kind: WindowKind::Floating,
        app_id: Some("olaria".into()),
        ..TitleBar::window_options()
    };
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        if let Some(title) = &title {
            window.set_window_title(title);
        }
        handle.set_active(true, window, cx);
        cx.new(|cx| FloatingTool::new(handle, editor, main, window, cx))
    });
    cx.spawn(async move |_| Ok(opening.await?.0))
}

impl FloatingTool {
    fn new(
        handle: Arc<dyn BasePanelView>,
        editor: WeakEntity<EditorView>,
        main: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = handle.panel_id(cx);
        let subscriptions = [
            cx.observe_window_bounds(window, |this, window, cx| {
                let (id, bounds) = (this.id, window.bounds());
                this.editor.update(cx, |editor, cx| editor.floating_moved(id, bounds, cx)).ok();
            }),
            cx.observe_keystrokes(Self::forward),
            // Without the main window this one would keep the program running.
            cx.on_window_closed({
                let this = window.window_handle();
                move |cx, _| {
                    if !cx.windows().contains(&main) {
                        this.update(cx, |_, window, _| window.remove_window()).ok();
                    }
                }
            }),
            cx.on_release(|this, cx| {
                let (id, editor, main) = (this.id, this.editor.clone(), this.main);
                cx.defer(move |cx| {
                    main.update(cx, |_, window, cx| {
                        editor.update(cx, |editor, cx| editor.floating_closed(id, window, cx)).ok();
                    })
                    .ok();
                });
            }),
        ];
        Self { id, handle, editor, main, _subscriptions: subscriptions }
    }

    /// The shortcuts of the whole program, such as F5, act on the main window.
    fn forward(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = &event.action else { return };
        // The observers hear the keys of every window.
        if !window.is_window_active() || window.window_handle() == self.main {
            return;
        }
        let is_ours = window
            .root::<gpui_kit::component::Root>()
            .flatten()
            .is_some_and(|root| root.read(cx).view().entity_id() == cx.entity_id());
        if !is_ours || window.is_action_available(action.as_ref(), cx) {
            return;
        }
        self.dispatch(action.boxed_clone(), cx);
    }

    fn dispatch(&self, action: Box<dyn gpui_kit::Action>, cx: &mut Context<Self>) {
        let main = self.main;
        cx.defer(move |cx| {
            main.update(cx, |_, window, cx| window.dispatch_action(action, cx)).ok();
        });
    }

    fn dock(&mut self, cx: &mut Context<Self>) {
        let (id, editor, main) = (self.id, self.editor.clone(), self.main);
        cx.defer(move |cx| {
            main.update(cx, |_, window, cx| {
                editor.update(cx, |editor, cx| editor.dock_back(id, window, cx)).ok();
            })
            .ok();
        });
    }
}

impl Render for FloatingTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = PanelHandle::of(&self.handle);
        let title = match (title_of(&self.handle, cx), &panel) {
            (Some(title), _) => title.into_any_element(),
            (None, Some(panel)) => panel.title(window, cx),
            (None, None) => div().into_any_element(),
        };
        let buttons = panel.and_then(|panel| panel.toolbar_buttons(window, cx)).unwrap_or_default();
        let bar = h_flex()
            .size_full()
            .gap_1()
            .pr_1()
            .child(div().flex_1().min_w_0().truncate().text_size(ui(13.)).child(title))
            .children(buttons.into_iter().map(|button| button.xsmall().ghost()))
            .child(
                Button::new("dock-back")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AppIcon::PanelRight))
                    .label("Encaixar")
                    .tooltip("Voltar para a janela principal")
                    .on_click(cx.listener(|this, _, _, cx| this.dock(cx))),
            );
        v_flex()
            .id("floating-tool")
            .key_context("Workspace")
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(ui(13.))
            .on_action(cx.listener(|this, action: &ToggleExternalCode, _, cx| {
                this.dispatch(Box::new(action.clone()), cx);
            }))
            .child(TitleBar::new().child(bar))
            .child(div().flex_1().min_h_0().child(self.handle.view()))
    }
}
