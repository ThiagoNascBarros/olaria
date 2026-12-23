//! Questions to the user that can be awaited in async code.

use std::rc::Rc;

use gpui_kit::{
    App, AppContext as _, AsyncWindowContext, ParentElement as _, SharedString, Styled as _,
    Window,
    component::{
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        input::{Input, InputEvent, InputState},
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

/// Pasting a cut item where its name is taken: "Substituir" sends the other to the trash, "Manter
/// os dois" gives the moved item a new name. `None` is "Cancelar".
pub async fn ask_move_conflict(
    name: &str,
    cx: &mut AsyncWindowContext,
) -> Option<olaria_core::files::ConflictChoice> {
    use olaria_core::files::ConflictChoice;
    let choices = vec![
        Choice::new("Cancelar", Tone::Neutral, None),
        Choice::new("Substituir", Tone::Danger, Some(ConflictChoice::Replace)),
        Choice::new("Manter os dois", Tone::Primary, Some(ConflictChoice::KeepBoth)),
    ];
    let message =
        format!("Já existe {name} nesta pasta. Substituir manda o que está aqui para a lixeira.");
    ask(format!("Mover {name}"), message, choices, cx).await.flatten()
}

/// "Remover da solução": the project leaves the solution, its files stay.
pub async fn confirm_remove_project(name: &str, cx: &mut AsyncWindowContext) -> bool {
    let choices = vec![
        Choice::new("Cancelar", Tone::Neutral, false),
        Choice::new("Remover", Tone::Danger, true),
    ];
    let message = "O projeto sai da solução; os arquivos ficam no disco.";
    ask(format!("Remover {name}"), message, choices, cx).await.unwrap_or(false)
}

/// Checks a name while it is typed: the error to show, or `None` if it is fine.
pub type Validate = Rc<dyn Fn(&str) -> Option<String>>;

/// What "Excluir" says before sending to the trash: the name, and for a folder how many files
/// go with it.
pub fn delete_message(name: &str, folder: Option<usize>) -> String {
    match folder {
        None => format!("{name} será movido para a lixeira."),
        Some(0) => format!("A pasta {name} será movida para a lixeira."),
        Some(1) => format!("A pasta {name} e o arquivo dentro dela serão movidos para a lixeira."),
        Some(count) => {
            format!(
                "A pasta {name} e os {count} arquivos dentro dela serão movidos para a lixeira."
            )
        }
    }
}

/// Confirms sending `name` to the trash. `true` to go ahead.
pub async fn confirm_delete(
    name: &str,
    folder: Option<usize>,
    cx: &mut AsyncWindowContext,
) -> bool {
    let choices = vec![
        Choice::new("Cancelar", Tone::Neutral, false),
        Choice::new("Excluir", Tone::Danger, true),
    ];
    ask(format!("Excluir {name}"), delete_message(name, folder), choices, cx).await == Some(true)
}

/// Second question, when open tabs inside have unsaved changes.
pub async fn confirm_losing_changes(cx: &mut AsyncWindowContext) -> bool {
    let message = "Há alterações não salvas nos arquivos excluídos. Elas serão perdidas.";
    let choices = vec![
        Choice::new("Cancelar", Tone::Neutral, false),
        Choice::new("Excluir", Tone::Danger, true),
    ];
    ask("Alterações não salvas", message, choices, cx).await == Some(true)
}

/// Second question, when "Substituir" would close tabs with unsaved changes.
pub async fn confirm_replace_losing_changes(cx: &mut AsyncWindowContext) -> bool {
    let message = "Há alterações não salvas no arquivo que será substituído. Elas serão perdidas.";
    let choices = vec![
        Choice::new("Cancelar", Tone::Neutral, false),
        Choice::new("Substituir", Tone::Danger, true),
    ];
    ask("Alterações não salvas", message, choices, cx).await == Some(true)
}

/// The trash is on another disk: deleting cannot be undone.
pub async fn confirm_delete_permanently(name: &str, cx: &mut AsyncWindowContext) -> bool {
    let message =
        format!("A lixeira fica em outro disco. {name} será excluído de vez, sem como desfazer.");
    let choices = vec![
        Choice::new("Cancelar", Tone::Neutral, false),
        Choice::new("Excluir de vez", Tone::Danger, true),
    ];
    ask("Excluir de vez", message, choices, cx).await == Some(true)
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

/// "Usar o mais novo instalado" when `global.json` has nothing but the SDK.
pub async fn confirm_delete_global_json(cx: &mut AsyncWindowContext) -> bool {
    let message = "O global.json só fixa o SDK. Sem essa parte ele fica vazio e será excluído.";
    let choices = vec![
        Choice::new("Cancelar", Tone::Neutral, false),
        Choice::new("Excluir global.json", Tone::Danger, true),
    ];
    ask("Usar o mais novo SDK instalado", message, choices, cx).await == Some(true)
}

/// A package source answered 401: user and password (or token), as Visual Studio asks. It is the
/// one form in a dialog, since it is a security question. `None` if the user gives up.
pub async fn ask_credentials(
    source: &str,
    cx: &mut AsyncWindowContext,
) -> Option<(String, String)> {
    let message: SharedString =
        format!("A fonte {source} pede login. A senha fica no chaveiro do sistema.").into();
    let (sender, receiver) = async_channel::bounded(1);
    cx.update(|window, cx| {
        let user = cx.new(|cx| InputState::new(window, cx).placeholder("Usuário"));
        let password = cx.new(|cx| InputState::new(window, cx).placeholder("Senha ou token"));
        password.update(cx, |state, cx| state.set_masked(true, window, cx));
        let submit = {
            let (user, password) = (user.clone(), password.clone());
            move |window: &mut Window, cx: &mut App| {
                let answer = (
                    user.read(cx).value().trim().to_owned(),
                    password.read(cx).value().to_string(),
                );
                sender.try_send(answer).ok();
                window.close_dialog(cx);
            }
        };
        let (field, secret) = (user.clone(), password.clone());
        window.open_dialog(cx, move |dialog, _, cx| {
            let submit = submit.clone();
            dialog
                .w(ui_px(440., cx))
                .overlay_closable(false)
                .title("Credenciais da fonte de pacotes")
                .child(
                    gpui_kit::component::v_flex()
                        .gap_2()
                        .child(div().child(message.clone()))
                        .child(Input::new(&field).id("credential-user").aria_label("Usuário"))
                        .child(
                            Input::new(&secret)
                                .id("credential-password")
                                .aria_label("Senha")
                                .mask_toggle(),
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
                                    .label("Entrar")
                                    .on_click(move |_, window, cx| submit(window, cx)),
                            ),
                    ),
                )
        });
        user.update(cx, |input, cx| input.focus(window, cx));
    })
    .ok()?;
    receiver
        .recv()
        .await
        .ok()
        .filter(|(user, password): &(String, String)| !user.is_empty() && !password.is_empty())
}

/// `Ctrl+K, Ctrl+L`, as Visual Studio asks.
pub async fn confirm_clear_bookmarks(cx: &mut AsyncWindowContext) -> bool {
    let choices =
        vec![Choice::new("Não", Tone::Neutral, false), Choice::new("Sim", Tone::Danger, true)];
    ask("Indicadores", "Excluir todos os indicadores?", choices, cx).await == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_message_names_the_item_and_counts_files() {
        assert_eq!(delete_message("Pedido.cs", None), "Pedido.cs será movido para a lixeira.");
        assert_eq!(delete_message("Vazia", Some(0)), "A pasta Vazia será movida para a lixeira.");
        assert_eq!(
            delete_message("Modelos", Some(1)),
            "A pasta Modelos e o arquivo dentro dela serão movidos para a lixeira."
        );
        assert_eq!(
            delete_message("Modelos", Some(3)),
            "A pasta Modelos e os 3 arquivos dentro dela serão movidos para a lixeira."
        );
    }
}
