//! Menu bar, with an icon on each item.
//!
//! The kit's bar takes no icons, so this one redoes only the bar; the menus are still the kit's.

use std::rc::Rc;

use gpui_kit::{
    Action, Anchor, App, Context, DismissEvent, Entity, FocusHandle, Focusable as _, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, anchored,
    component::{
        ActiveTheme as _, Icon, Selectable as _, Side, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{PopupMenu, PopupMenuItem},
    },
    deferred, div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{assets::AppIcon, theme::ui_px};

/// A row of a menu.
pub enum Entry {
    Separator,
    Item {
        icon: AppIcon,
        color: Hsla,
        label: SharedString,
        action: Box<dyn Action>,
        disabled: bool,
        checked: bool,
    },
    /// An item that shows a chord, such as `Ctrl+K, Ctrl+C`, next to its label.
    Chord {
        icon: AppIcon,
        color: Hsla,
        label: SharedString,
        keys: SharedString,
        action: Box<dyn Action>,
        disabled: bool,
    },
    Submenu {
        icon: AppIcon,
        color: Hsla,
        label: SharedString,
        entries: Rc<Vec<Entry>>,
    },
}

pub struct MenuDefinition {
    pub name: &'static str,
    pub entries: Vec<Entry>,
}

type Definitions = dyn Fn(&App) -> Vec<MenuDefinition>;

struct OpenMenu {
    index: usize,
    menu: Entity<PopupMenu>,
    _subscription: Subscription,
}

pub struct MenuBar {
    names: Vec<&'static str>,
    /// Builds the menus when opening, so check marks and disabled items reflect the current state.
    definitions: Box<Definitions>,
    open: Option<OpenMenu>,
    /// Who had focus before: it receives the chosen action.
    previous_focus: Option<FocusHandle>,
}

impl MenuBar {
    pub fn new(
        names: Vec<&'static str>,
        definitions: impl Fn(&App) -> Vec<MenuDefinition> + 'static,
    ) -> Self {
        Self { names, definitions: Box::new(definitions), open: None, previous_focus: None }
    }

    fn open(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(definition) = (self.definitions)(cx).into_iter().nth(index) else { return };
        if self.open.is_none() {
            self.previous_focus = window.focused(cx);
        }
        let context = self.previous_focus.clone();
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            // The kit stops at half the window, which hides the end of the longest menus.
            let height = window.viewport_size().height - ui_px(48., cx);
            let menu = menu.accessibility_label(definition.name).max_h(height);
            let menu = match context {
                Some(context) => menu.action_context(context),
                None => menu,
            };
            fill(menu, &definition.entries, window, cx)
        });
        let subscription =
            cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, window, cx| {
                // When moving from one menu to another, the previous one's notice arrives later.
                if this.open.as_ref().is_some_and(|open| open.menu == *menu) {
                    this.close(window, cx);
                }
            });
        menu.focus_handle(cx).focus(window, cx);
        self.open = Some(OpenMenu { index, menu, _subscription: subscription });
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = None;
        if let Some(previous) = self.previous_focus.take() {
            previous.focus(window, cx);
        }
        cx.notify();
    }

    fn toggle(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        match &self.open {
            Some(open) if open.index == index => self.close(window, cx),
            _ => self.open(index, window, cx),
        }
    }

    /// Arrow keys move to the adjacent menu when the current one does not use them for a submenu.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let count = self.names.len();
        let next = match event.keystroke.key.as_str() {
            "left" => (open.index + count - 1) % count,
            "right" => (open.index + 1) % count,
            _ => return,
        };
        cx.stop_propagation();
        self.open(next, window, cx);
    }
}

fn fill(
    mut menu: PopupMenu,
    entries: &[Entry],
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    // On the left, the check mark would take the icon's place.
    menu = menu.check_side(Side::Right);
    for entry in entries {
        menu = match entry {
            Entry::Separator => menu.separator(),
            Entry::Item { icon, color, label, action, disabled, checked } => menu.item(
                PopupMenuItem::new(label.clone())
                    .icon(Icon::new(*icon).text_color(*color))
                    .action(action.boxed_clone())
                    .disabled(*disabled)
                    .checked(*checked),
            ),
            Entry::Chord { icon, color, label, keys, action, disabled } => {
                let (text, keys) = (label.clone(), keys.clone());
                menu.item(
                    PopupMenuItem::element(move |_, cx| {
                        h_flex().flex_1().justify_between().gap_4().child(text.clone()).child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(keys.clone()),
                        )
                    })
                    .icon(Icon::new(*icon).text_color(*color))
                    .accessibility_label(label.clone())
                    .action(action.boxed_clone())
                    .disabled(*disabled),
                )
            }
            Entry::Submenu { icon, color, label, entries } => {
                let icon = Icon::new(*icon).text_color(*color);
                let entries = entries.clone();
                menu.submenu_with_icon(
                    Some(icon),
                    label.clone(),
                    window,
                    cx,
                    move |menu, window, cx| fill(menu, &entries, window, cx),
                )
            }
        };
    }
    menu
}

impl Render for MenuBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.open.as_ref().map(|open| (open.index, open.menu.clone()));
        h_flex().id("menu-bar").gap_1().on_key_down(cx.listener(Self::on_key)).children(
            self.names.clone().into_iter().enumerate().map(|(index, name)| {
                let menu = open.as_ref().filter(|(current, _)| *current == index);
                let menu = menu.map(|(_, menu)| menu.clone());
                div()
                    .id(index)
                    .relative()
                    .child(
                        Button::new("menu")
                            .small()
                            .compact()
                            .ghost()
                            .label(name)
                            .selected(menu.is_some())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    // Without this, clicking starts dragging the window.
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    this.toggle(index, window, cx);
                                }),
                            )
                            // The mouse already opened it on press; this handles the keyboard.
                            .on_click(cx.listener(move |this, event, window, cx| {
                                if !matches!(event, gpui_kit::ClickEvent::Mouse(_)) {
                                    this.toggle(index, window, cx);
                                }
                            })),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                        if *hovered && this.open.as_ref().is_some_and(|open| open.index != index) {
                            this.open(index, window, cx);
                        }
                    }))
                    .when_some(menu, |item, menu| {
                        item.child(deferred(
                            anchored()
                                .anchor(Anchor::TopLeft)
                                .snap_to_window_with_margin(px(8.))
                                .child(div().occlude().top_1().child(menu)),
                        ))
                    })
            }),
        )
    }
}
