//! Perguntas ao usuário que podem ser aguardadas em código assíncrono.

use gpui_kit::{
    AsyncWindowContext, ParentElement as _, SharedString, Styled as _,
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
    },
    div, px,
};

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

/// Mostra uma pergunta e espera a resposta. `None` se o usuário fechar sem escolher.
pub async fn ask<T: Copy + 'static>(
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    choices: Vec<Choice<T>>,
    cx: &mut AsyncWindowContext,
) -> Option<T> {
    let (title, message) = (title.into(), message.into());
    // Quando o diálogo some, por qualquer motivo, o remetente some junto e a espera termina.
    let (sender, receiver) = async_channel::bounded(1);
    cx.update(|window, cx| {
        window.open_dialog(cx, move |dialog, _, _| {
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
                .w(px(460.))
                .overlay_closable(false)
                .title(title.clone())
                .child(div().child(message.clone()))
                .footer(DialogFooter::new().child(h_flex().gap_2().children(buttons)))
        });
    })
    .ok()?;
    receiver.recv().await.ok()
}
