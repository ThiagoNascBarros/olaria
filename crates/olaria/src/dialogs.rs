//! Questions to the user that can be awaited in async code.

use std::{ops::Range, rc::Rc};

use gpui_kit::{
    App, AppContext as _, AsyncWindowContext, ParentElement as _, SharedString, Styled as _,
    Window,
    component::{
        ActiveTheme as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
};

use crate::theme::ui_px;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Primary,
    Danger,
    Neutral,
}

#[derive(Clone)]
pub struct Choice<T> {
    pub label: &'static str,
    pub tone: Tone,
    pub value: T,
}

impl<T> Choice<T> {
    pub fn new(label: &'static str, tone: Tone, value: T) -> Self {
        Self { label, tone, value }
    }
}

/// Shows a question and waits for the answer. `None` if the user closes without choosing.
pub async fn ask<T: Copy + 'static>(
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    choices: Vec<Choice<T>>,
    cx: &mut AsyncWindowContext,
) -> Option<T> {
    let (title, message) = (title.into(), message.into());
    // When the dialog goes away, for whatever reason, the sender goes with it and the wait ends.
    let (sender, receiver) = async_channel::bounded(1);
    cx.update(|window, cx| {
        window.open_dialog(cx, move |dialog, _, cx| {
            let buttons = choices.iter().enumerate().map(|(index, choice)| {
                let (sender, value) = (sender.clone(), choice.value);
                let button = Button::new(("choice", index)).label(choice.label);
                let button = match choice.tone {
                    Tone::Primary => button.primary(),
                    Tone::Danger => button.danger(),
                    Tone::Neutral => button.outline(),
                };
                button.on_click(move |_, window, cx| {
                    sender.try_send(value).ok();
                    window.close_dialog(cx);
                })
            });
            dialog
                .w(ui_px(460., cx))
                .overlay_closable(false)
                .title(title.clone())
                .child(div().child(message.clone()))
                .footer(DialogFooter::new().child(h_flex().gap_2().children(buttons)))
        });
    })
    .ok()?;
    receiver.recv().await.ok()
}

/// After renaming `Pedido.cs`, whether to rename the type `Pedido` and its references too, as
/// Visual Studio asks. `Some(true)` is "Sim", `Some(false)` "Não", `None` "Cancelar".
pub async fn ask_rename_type(
    type_name: &str,
    references: usize,
    cx: &mut AsyncWindowContext,
) -> Option<bool> {
    let what = match references {
        0 => format!("Renomear também o tipo {type_name}?"),
        1 => format!("Renomear também o tipo {type_name} e 1 referência?"),
        count => format!("Renomear também o tipo {type_name} e {count} referências?"),
    };
    let choices = vec![
        Choice::new("Cancelar", Tone::Neutral, None),
        Choice::new("Não", Tone::Neutral, Some(false)),
        Choice::new("Sim", Tone::Primary, Some(true)),
    ];
    ask("Renomear arquivo", what, choices, cx).await.flatten()
}

/// Checks a name while it is typed: the error to show, or `None` if it is fine.
pub type Validate = Rc<dyn Fn(&str) -> Option<String>>;

/// Asks for a name, checking it at each key. Confirming is refused while there is an error.
///
/// `select` is the part of `initial` that starts selected, in bytes; `None` selects everything.
pub async fn ask_name(
    title: impl Into<SharedString>,
    confirm: &'static str,
    initial: impl Into<SharedString>,
    select: Option<Range<usize>>,
    validate: Validate,
    cx: &mut AsyncWindowContext,
) -> Option<String> {
    let (title, initial) = (title.into(), initial.into());
    let (sender, receiver) = async_channel::bounded(1);
    cx.update(|window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        let first = validate(&input.read(cx).value());
        let error = cx.new(|_| first);
        let submit = {
            // Weak: the input's own subscription keeps this, and the dialog must be able to go.
            let (input, error, validate) = (input.downgrade(), error.downgrade(), validate.clone());
            move |window: &mut Window, cx: &mut App| {
                let Some(value) =
                    input.upgrade().map(|input| input.read(cx).value().trim().to_owned())
                else {
                    return;
                };
                let problem = validate(&value);
                if problem.is_some() {
                    error
                        .update(cx, |error, cx| {
                            *error = problem;
                            cx.notify();
                        })
                        .ok();
                    return;
                }
                sender.try_send(value).ok();
                window.close_dialog(cx);
            }
        };
        let on_enter = submit.clone();
        window
            .subscribe(&input, cx, {
                let error = error.downgrade();
                move |input, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => on_enter(window, cx),
                    InputEvent::Change => {
                        let problem = validate(input.read(cx).value().trim());
                        error
                            .update(cx, |error, cx| {
                                *error = problem;
                                cx.notify();
                            })
                            .ok();
                    }
                    InputEvent::Focus | InputEvent::Blur => {}
                }
            })
            .detach();
        let field = input.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let submit = submit.clone();
            let problem = error.read(cx).clone();
            dialog
                .w(ui_px(420., cx))
                .on_ok(|_, _, _| false)
                .title(title.clone())
                .child(
                    v_flex()
                        .gap_1()
                        .child(Input::new(&field).id("dialog-text").aria_label(title.clone()))
                        .children(
                            problem
                                .map(|problem| div().text_color(cx.theme().danger).child(problem)),
                        ),
                )
                .footer(
                    DialogFooter::new().child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("cancel")
                                    .outline()
                                    .label("Cancelar")
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("confirm")
                                    .primary()
                                    .label(confirm)
                                    .on_click(move |_, window, cx| submit(window, cx)),
                            ),
                    ),
                )
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            match select {
                Some(range) => input.set_selected_range(range, cx),
                None => input.select_all(window, cx),
            }
        });
    })
    .ok()?;
    receiver.recv().await.ok()
}

/// Asks for a short text, which may be empty. `None` if the user gives up.
pub async fn ask_text(
    title: impl Into<SharedString>,
    confirm: &'static str,
    initial: impl Into<SharedString>,
    cx: &mut AsyncWindowContext,
) -> Option<String> {
    let (title, initial) = (title.into(), initial.into());
    let (sender, receiver) = async_channel::bounded(1);
    cx.update(|window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        let submit = {
            let input = input.clone();
            move |window: &mut Window, cx: &mut App| {
                sender.try_send(input.read(cx).value().trim().to_owned()).ok();
                window.close_dialog(cx);
            }
        };
        let on_enter = submit.clone();
        window
            .subscribe(&input, cx, move |_, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    on_enter(window, cx);
                }
            })
            .detach();
        let field = input.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let submit = submit.clone();
            dialog
                .w(ui_px(420., cx))
                .title(title.clone())
                .child(Input::new(&field).id("dialog-text").aria_label(title.clone()))
                .footer(
                    DialogFooter::new().child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("cancel")
                                    .outline()
                                    .label("Cancelar")
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("confirm")
                                    .primary()
                                    .label(confirm)
                                    .on_click(move |_, window, cx| submit(window, cx)),
                            ),
                    ),
                )
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    })
    .ok()?;
    receiver.recv().await.ok()
}
