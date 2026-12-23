//! What is drawn over the code of a tab while debugging: the DataTip under the mouse and the
//! ones fixed in the lines.

use std::{cell::Cell, collections::HashMap, rc::Rc};

use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, DispatchPhase, Entity,
    InteractiveElement as _, IntoElement, MouseMoveEvent, ParentElement as _, Pixels, Point,
    Render, StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    WeakEntity, Window, anchored, canvas,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState, RopeExt as _},
        v_flex,
    },
    deferred, div, point,
    prelude::FluentBuilder as _,
    px,
};

use super::{Debugger, Tree};
use crate::{
    assets::AppIcon,
    theme::{ui, ui_px},
    views::editor::{DocumentPanel, VariableTree},
};

/// How far the mouse may go from the DataTip before it closes.
const REACH: Pixels = px(12.);
/// Of a balloon while Ctrl is held, to see the code behind.
const TRANSPARENT: f32 = 0.15;

/// A fixed DataTip, as drawn.
struct PinView {
    tree: Entity<VariableTree>,
    comment: Entity<InputState>,
    /// The comment is open for writing.
    writing: bool,
    _subscription: Subscription,
}

pub(super) struct DataTips {
    debugger: Entity<Debugger>,
    panel: WeakEntity<DocumentPanel>,
    tip: Entity<VariableTree>,
    pins: HashMap<usize, PinView>,
    /// Where the DataTip was last drawn.
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Of this layer, as last drawn.
    origin: Rc<Cell<Option<Point<Pixels>>>>,
    see_through: bool,
    _subscriptions: [Subscription; 2],
}

/// A place in the window for each fixed DataTip in view.
type Places = Vec<(usize, Point<Pixels>)>;

impl DataTips {
    pub(super) fn new(
        debugger: Entity<Debugger>,
        panel: &Entity<DocumentPanel>,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = panel.read(cx).editor().clone();
        let subscriptions = [
            cx.observe(&debugger, |_, _, cx| cx.notify()),
            cx.observe(&editor, |_, _, cx| cx.notify()),
        ];
        Self {
            tip: cx.new(|cx| VariableTree::new(Tree::Tip, debugger.clone(), cx)),
            debugger,
            panel: panel.downgrade(),
            pins: HashMap::new(),
            bounds: Rc::default(),
            origin: Rc::default(),
            see_through: false,
            _subscriptions: subscriptions,
        }
    }

    /// The bounds of the expression of the DataTip, in the window.
    fn tip_target(&self, cx: &App) -> Option<Bounds<Pixels>> {
        let panel = self.panel.upgrade()?;
        let panel = panel.read(cx);
        let tip = self.debugger.read(cx).tip.as_ref()?;
        let range = tip.range.clone();
        (tip.path == panel.document().path())
            .then(|| panel.editor().read(cx).range_to_bounds(&range))
            .flatten()
    }

    /// At the right of the line, one below the other when they share it.
    fn pin_places(&self, cx: &App) -> Places {
        let Some(panel) = self.panel.upgrade() else { return Vec::new() };
        let panel = panel.read(cx);
        let editor = panel.editor().read(cx);
        let debugger = self.debugger.read(cx);
        let mut taken: HashMap<usize, usize> = HashMap::new();
        let mut places = Vec::new();
        for pin in debugger.pins.iter().filter(|pin| pin.tip.path == panel.document().path()) {
            let Some(row) = editor.row_bounds(pin.tip.line) else { continue };
            let before = taken.entry(pin.tip.line).or_default();
            let y = row.top() + ui_px(26., cx) * *before as f32;
            *before += 1;
            places.push((pin.id, point(row.right() - ui_px(28., cx), y)));
        }
        places
    }

    /// Closes the DataTip when the mouse goes away from it and from what it is about.
    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let is_open = self.debugger.read(cx).tip.is_some();
        if !is_open || self.tip.read(cx).is_editing() {
            return;
        }
        // Another tab shows it.
        let Some(target) = self.tip_target(cx) else { return };
        let near = |bounds: Bounds<Pixels>| bounds.dilate(REACH).contains(&event.position);
        if !near(target) && !self.bounds.get().is_some_and(near) {
            self.bounds.set(None);
            self.debugger.update(cx, |debugger, cx| debugger.close_tip(cx));
        }
    }

    fn pin(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.panel.upgrade() else { return };
        let Some(start) = self.debugger.read(cx).tip.as_ref().map(|tip| tip.range.start) else {
            return;
        };
        let line = panel.read(cx).editor().read(cx).text().offset_to_position(start).line;
        self.debugger.update(cx, |debugger, cx| debugger.pin_tip(line as usize, cx));
    }

    /// The views of the fixed ones, created the first time they are drawn.
    fn sync_pins(&mut self, places: &Places, window: &mut Window, cx: &mut Context<Self>) {
        let known: Vec<_> = self.debugger.read(cx).pins.iter().map(|pin| pin.id).collect();
        self.pins.retain(|id, _| known.contains(id));
        for (id, _) in places {
            if self.pins.contains_key(id) {
                continue;
            }
            let id = *id;
            let pins = &self.debugger.read(cx).pins;
            let text = pins.iter().find(|pin| pin.id == id).map(|pin| pin.tip.comment.clone());
            let comment = cx.new(|cx| {
                let input = InputState::new(window, cx).placeholder("Comentário");
                input.default_value(text.unwrap_or_default())
            });
            let subscription =
                cx.subscribe(&comment, move |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                        let text = input.read(cx).value().trim().to_owned();
                        this.debugger.update(cx, |debugger, cx| debugger.comment_pin(id, text, cx));
                        if let Some(view) = this.pins.get_mut(&id) {
                            view.writing = false;
                        }
                        cx.notify();
                    }
                });
            let debugger = self.debugger.clone();
            let tree = cx.new(|cx| VariableTree::new(Tree::Pin(id), debugger, cx));
            let view = PinView { tree, comment, writing: false, _subscription: subscription };
            self.pins.insert(id, view);
        }
    }

    fn render_tip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let target = self.tip_target(cx)?;
        let bounds = self.bounds.clone();
        let tip = balloon("datatip", self.see_through, cx)
            .aria_label("DataTip")
            .test_support()
            .child(
                canvas(move |drawn, _, _| bounds.set(Some(drawn)), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(
                h_flex()
                    .items_start()
                    .child(
                        div()
                            .id("datatip-values")
                            .min_w(ui(220.))
                            .max_w(ui(560.))
                            .max_h(ui(320.))
                            .overflow_y_scroll()
                            .child(self.tip.clone()),
                    )
                    .child(
                        div().flex_none().pr_1().child(
                            Button::new("pin-datatip")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(AppIcon::Pin).size(ui(12.)))
                                .tooltip("Fixar no código")
                                .accessibility_label("Fixar DataTip")
                                .on_click(cx.listener(|this, _, _, cx| this.pin(cx))),
                        ),
                    ),
            );
        let place = point(target.left(), target.bottom() + ui_px(2., cx));
        let anchored = anchored().position(place).snap_to_window_with_margin(px(8.)).child(tip);
        Some(deferred(anchored).with_priority(1).into_any_element())
    }

    fn render_pin(
        &self,
        id: usize,
        place: Point<Pixels>,
        origin: Point<Pixels>,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let view = self.pins.get(&id)?;
        let pin = self.debugger.read(cx).pins.iter().find(|pin| pin.id == id)?;
        let (expression, comment) = (pin.tip.expression.clone(), pin.tip.comment.clone());
        let is_live = self.debugger.read(cx).stopped().is_some();
        let small = |name: &'static str, icon: AppIcon| {
            Button::new((name, id)).ghost().xsmall().icon(Icon::new(icon).size(ui(12.)))
        };
        let balloon = balloon(("pinned", id), self.see_through, cx)
            .aria_label(format!("Fixado: {expression}"))
            .test_support()
            .absolute()
            .top(place.y - origin.y)
            .right(origin.x + width - place.x)
            // Of the last stop, while the program runs.
            .when(!is_live && !self.see_through, |balloon| {
                balloon.text_color(cx.theme().muted_foreground)
            })
            .child(
                h_flex()
                    .items_start()
                    .child(div().min_w(ui(160.)).max_w(ui(480.)).child(view.tree.clone()))
                    .child(
                        h_flex()
                            .flex_none()
                            .pr_1()
                            .child(
                                small("comment-pin", AppIcon::Edit)
                                    .tooltip("Comentário")
                                    .accessibility_label(format!("Comentar {expression}"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let Some(view) = this.pins.get_mut(&id) else { return };
                                        view.writing = true;
                                        let input = view.comment.clone();
                                        input.update(cx, |input, cx| input.focus(window, cx));
                                        cx.notify();
                                    })),
                            )
                            .child(
                                small("unpin", AppIcon::Dismiss)
                                    .tooltip("Desafixar")
                                    .accessibility_label(format!("Desafixar {expression}"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.debugger
                                            .update(cx, |debugger, cx| debugger.unpin(id, cx));
                                    })),
                            ),
                    ),
            )
            .when(view.writing, |balloon| {
                balloon.child(
                    div().p_1().child(
                        Input::new(&view.comment)
                            .id("pin-comment")
                            .xsmall()
                            .aria_label("Comentário do DataTip"),
                    ),
                )
            })
            .when(!view.writing && !comment.is_empty(), |balloon| {
                balloon.child(
                    div()
                        .px_2()
                        .pb_1()
                        .text_color(cx.theme().muted_foreground)
                        .child(comment.clone()),
                )
            });
        Some(balloon.into_any_element())
    }
}

/// The box of a DataTip.
fn balloon(
    id: impl Into<gpui_kit::ElementId>,
    see_through: bool,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    v_flex()
        .id(id)
        .occlude()
        .bg(cx.theme().popover)
        .text_color(cx.theme().popover_foreground)
        .text_size(ui(12.))
        .border_1()
        .border_color(cx.theme().border)
        .rounded(cx.theme().radius)
        .shadow_md()
        .when(see_through, |balloon| balloon.opacity(TRANSPARENT))
}

impl Render for DataTips {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let places = self.pin_places(cx);
        self.sync_pins(&places, window, cx);
        let origin = self.origin.get();
        let tip = self.render_tip(cx);
        let layer = div().id("datatips").absolute().top_0().left_0().size_full().overflow_hidden();
        let this = cx.entity();
        let (used, known) = ((places.clone(), origin), self.origin.clone());
        // The places come from the last drawing of the code: if this one moved it, draw again.
        let watch = canvas(
            {
                let this = this.clone();
                move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                    known.set(Some(bounds.origin));
                    if (this.read(cx).pin_places(cx), Some(bounds.origin)) != used {
                        window.on_next_frame(move |_, cx| this.update(cx, |_, cx| cx.notify()));
                    }
                    bounds
                }
            },
            move |_, _, window: &mut Window, _: &mut App| {
                let moved = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        moved.update(cx, |this, cx| this.on_mouse_move(event, cx));
                    }
                });
                window.on_modifiers_changed(move |event, _, cx| {
                    this.update(cx, |this, cx| {
                        let has_balloon =
                            this.debugger.read(cx).tip.is_some() || !this.pins.is_empty();
                        let see_through = event.modifiers.control && has_balloon;
                        if this.see_through != see_through {
                            this.see_through = see_through;
                            cx.notify();
                        }
                    });
                });
            },
        )
        .absolute()
        .size_full();
        // The layer takes the size of the code, which the lines know.
        let width = self.panel.upgrade().and_then(|panel| {
            let editor = panel.read(cx).editor().read(cx);
            Some(editor.input_bounds().right() - origin?.x)
        });
        let pins: Vec<_> = match (origin, width) {
            (Some(origin), Some(width)) => places
                .into_iter()
                .filter_map(|(id, place)| self.render_pin(id, place, origin, width, cx))
                .collect(),
            _ => Vec::new(),
        };
        layer.child(watch).children(pins).children(tip)
    }
}
