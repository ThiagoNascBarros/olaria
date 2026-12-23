//! "Ir para linha" (`Ctrl+G`): a small box at the top, as in Visual Studio.

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::navigation::query::parse_go_to_line;

use crate::theme::ui;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoToLineEvent {
    /// Line and column, starting at 0.
    Go(u32, u32),
    Dismiss,
}

pub struct GoToLine {
    lines: u32,
    input: Entity<InputState>,
    error: Option<SharedString>,
    _subscription: Subscription,
}

impl EventEmitter<GoToLineEvent> for GoToLine {}

impl GoToLine {
    /// `current` starts at 1 and comes selected, so typing replaces it.
    pub fn new(current: u32, lines: u32, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(current.to_string()));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { .. } => this.confirm(cx),
            InputEvent::Change => {
                this.error = None;
                cx.notify();
            }
            InputEvent::Focus | InputEvent::Blur => {}
        });
        Self { lines: lines.max(1), input, error: None, _subscription: subscription }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        match parse_go_to_line(&self.input.read(cx).value(), self.lines) {
            Ok((line, column)) => cx.emit(GoToLineEvent::Go(line - 1, column - 1)),
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
            }
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            cx.stop_propagation();
            cx.emit(GoToLineEvent::Dismiss);
        }
    }
}

impl Render for GoToLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = format!("Número da linha (1 - {}):", self.lines);
        div()
            .id("go-to-line")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .pt(ui(64.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(GoToLineEvent::Dismiss)),
            )
            .capture_key_down(cx.listener(Self::on_key))
            .child(
                v_flex()
                    .w(ui(320.))
                    .p_3()
                    .gap_2()
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius_lg)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().text_sm().child(label.clone()))
                    .child(Input::new(&self.input).id("go-to-line-input").aria_label(label))
                    .when_some(self.error.clone(), |box_, error| {
                        box_.child(
                            div()
                                .id("go-to-line-error")
                                .aria_label(error.clone())
                                .test_support()
                                .text_xs()
                                .text_color(cx.theme().danger)
                                .child(error),
                        )
                    }),
            )
    }
}
