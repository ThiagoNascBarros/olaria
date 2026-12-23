//! "Run to Click" (OLARIA-051): with the program stopped, the line under the mouse has a green
//! arrow that takes the program there.

use std::{cell::Cell, collections::BTreeSet, rc::Rc};

use gpui_kit::{
    App, Bounds, Context, DispatchPhase, Entity, InteractiveElement as _, IntoElement, MouseButton,
    MouseMoveEvent, ParentElement as _, Pixels, Point, Render, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestSupportExt as _, WeakEntity, Window, canvas,
    component::{
        Icon,
        input::{InputEvent, RopeExt as _},
        tooltip::Tooltip,
    },
    div, px,
};
use olaria_core::debug::step_targets::executable_lines;

use super::Debugger;
use crate::{
    actions::RunToLine,
    assets::AppIcon,
    theme::{accents, ui_px},
    views::editor::DocumentPanel,
};

/// Room for the arrow, before the first letter of the line.
const SIZE: f32 = 18.;

pub(super) struct RunToClick {
    debugger: Entity<Debugger>,
    panel: WeakEntity<DocumentPanel>,
    /// The line under the mouse, 0-based, while the program is stopped.
    line: Option<usize>,
    /// The lines with code. `None` after a change, until they are needed.
    lines: Option<BTreeSet<usize>>,
    origin: Rc<Cell<Point<Pixels>>>,
    _subscriptions: [Subscription; 2],
}

impl RunToClick {
    pub(super) fn new(
        debugger: Entity<Debugger>,
        panel: &Entity<DocumentPanel>,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = panel.read(cx).editor().clone();
        let subscriptions = [
            cx.observe(&debugger, |this, debugger, cx| {
                if this.line.is_some() && debugger.read(cx).stopped().is_none() {
                    this.line = None;
                    cx.notify();
                }
            }),
            cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.lines = None;
                    this.line = None;
                    cx.notify();
                }
            }),
        ];
        Self {
            debugger,
            panel: panel.downgrade(),
            line: None,
            lines: None,
            origin: Rc::default(),
            _subscriptions: subscriptions,
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let line = self.line_at(event.position, cx);
        if self.line != line {
            self.line = line;
            cx.notify();
        }
    }

    fn line_at(&mut self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let debugger = self.debugger.read(cx);
        debugger.stopped()?;
        let current = debugger.location();
        let panel = self.panel.upgrade()?;
        let panel = panel.read(cx);
        let editor = panel.editor().read(cx);
        let hit = editor.hit_test(position).filter(|hit| !hit.spacer)?;
        let line = hit.row?;
        // It is already there.
        if current.is_some_and(|(path, at)| at as usize == line && path == panel.document().path())
        {
            return None;
        }
        let lines = self.lines.get_or_insert_with(|| executable_lines(&editor.text().to_string()));
        lines.contains(&line).then_some(line)
    }

    /// Where the arrow goes: before the first letter of the line.
    fn place(&self, line: usize, cx: &App) -> Option<Bounds<Pixels>> {
        let panel = self.panel.upgrade()?;
        let editor = panel.read(cx).editor().read(cx);
        let text = editor.text();
        let start = text.line_start_offset(line);
        let indent = text.slice(start..text.line_end_offset(line)).chars();
        let start = start + indent.take_while(|letter| letter.is_whitespace()).count();
        let first = editor.range_to_bounds(&(start..start + 1))?;
        let size = ui_px(SIZE, cx);
        let origin = self.origin.get();
        let left = first.left() - size - px(2.) - origin.x;
        let top = first.center().y - size / 2. - origin.y;
        Some(Bounds::new(gpui_kit::point(left, top), gpui_kit::size(size, size)))
    }
}

impl Render for RunToClick {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let origin = self.origin.clone();
        let watch = canvas(
            move |bounds: Bounds<Pixels>, _, _| origin.set(bounds.origin),
            move |_, _, window: &mut Window, _: &mut App| {
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        this.update(cx, |this, cx| this.on_mouse_move(event, cx));
                    }
                });
            },
        )
        .absolute()
        .size_full();
        let place = self.line.and_then(|line| Some((line, self.place(line, cx)?)));
        let arrow = place.map(|(line, place)| {
            let green = accents(cx).olive;
            div()
                .id("run-to-click")
                .aria_label(format!("Executar até a linha {}", line + 1))
                .absolute()
                .left(place.left())
                .top(place.top())
                .size(place.size.width)
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .hover(|arrow| arrow.bg(green.opacity(0.2)))
                .child(Icon::new(AppIcon::Play).size(ui_px(SIZE * 0.8, cx)).text_color(green))
                .tooltip(|window, cx| {
                    Tooltip::new("Executar até aqui (Ctrl+F10)").build(window, cx)
                })
                // The code below does not get this click.
                .occlude()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    window.dispatch_action(Box::new(RunToLine(line)), cx);
                })
                .test_support()
        });
        div().absolute().top_0().left_0().size_full().child(watch).children(arrow)
    }
}
