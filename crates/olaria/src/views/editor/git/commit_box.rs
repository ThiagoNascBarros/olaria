//! The message, "Corrigir" and the commit button of the Git panel (OLARIA-058).

use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::Textarea,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
};
use olaria_core::vcs::git::Status;

use super::{GitEvent, GitPanel};

/// What to do after the commit, from the arrow next to the button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterCommit {
    Nothing,
    Push,
    /// Receives and then sends.
    Sync,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRequest {
    pub message: String,
    /// "Corrigir": in place of the last commit.
    pub amend: bool,
    pub then: AfterCommit,
}

impl GitPanel {
    pub(super) fn can_commit(&self, cx: &gpui_kit::App) -> bool {
        let has_changes = self.status.as_ref().is_some_and(|status| {
            let is_empty = status.staged.is_empty() && status.changes.is_empty();
            status.conflicts.is_empty() && (self.amend || !is_empty)
        });
        has_changes && self.busy.is_none() && !self.message.read(cx).value().trim().is_empty()
    }

    fn commit(&mut self, then: AfterCommit, cx: &mut Context<Self>) {
        if self.can_commit(cx) {
            let message = self.message.read(cx).value().trim().to_owned();
            let amend = self.amend;
            cx.emit(GitEvent::Commit(CommitRequest { message, amend, then }));
        }
    }

    pub fn is_amending(&self) -> bool {
        self.amend
    }

    fn set_amend(&mut self, amend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.amend = amend;
        let message = self.message(cx);
        if amend && message.trim().is_empty() {
            cx.emit(GitEvent::LoadLastMessage);
        } else if !amend && self.last_message.as_ref() == Some(&message) {
            // It was only there to be corrected.
            self.clear_message(window, cx);
        }
        cx.notify();
    }

    /// The message of the last commit, asked for by "Corrigir".
    pub fn set_last_message(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.amend && self.message(cx).trim().is_empty() {
            let text = SharedString::from(text);
            self.last_message = Some(text.clone());
            self.message.update(cx, |message, cx| message.set_value(text, window, cx));
        }
    }

    /// The commit was made with this message.
    pub fn committed(&mut self, used: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.amend = false;
        self.last_message = None;
        if self.message(cx) == used {
            self.clear_message(window, cx);
        }
        cx.notify();
    }

    pub(super) fn render_commit(
        &self,
        status: &Status,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let label = match (self.amend, status.staged.is_empty()) {
            (true, true) => "Corrigir só a mensagem",
            (true, false) => "Corrigir commit",
            (false, true) => "Confirmar tudo",
            (false, false) => "Confirmar preparadas",
        };
        // Already on the server: correcting it makes the two histories go apart.
        let sent_to = status.upstream.clone().filter(|_| self.amend && status.ahead == 0);
        let warning = sent_to.map(|upstream| {
            let text = format!("Este commit já está em {upstream}; corrigir exige push forçado.");
            div()
                .id("amend-warning")
                .aria_label(text.clone())
                .text_xs()
                .text_color(cx.theme().warning)
                .child(text)
                .test_support()
        });
        let can_commit = self.can_commit(cx);
        let this = cx.weak_entity();
        v_flex()
            .gap_2()
            .child(
                div()
                    .id("commit-message")
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        let key = &event.keystroke;
                        if key.key == "enter" && key.modifiers.control {
                            cx.stop_propagation();
                            this.commit(AfterCommit::Nothing, cx);
                        }
                    }))
                    .child(Textarea::new(&self.message).aria_label("Mensagem do commit")),
            )
            .child(
                h_flex()
                    .child(
                        Checkbox::new("amend")
                            .label("Corrigir")
                            .checked(self.amend)
                            .disabled(!status.has_commits || self.busy.is_some())
                            .on_click(cx.listener(|this, checked: &bool, window, cx| {
                                this.set_amend(*checked, window, cx);
                            })),
                    )
                    .child(div().flex_1())
                    .child(self.render_stash_menu(cx)),
            )
            .children(warning)
            .child(
                h_flex()
                    .gap_0p5()
                    .child(
                        Button::new("commit")
                            .primary()
                            .small()
                            .flex_1()
                            .label(self.busy.unwrap_or(label))
                            .accessibility_label("Confirmar alterações")
                            .tooltip("Ctrl+Enter")
                            .disabled(!can_commit)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.commit(AfterCommit::Nothing, cx);
                            })),
                    )
                    .child(
                        Button::new("commit-more")
                            .primary()
                            .small()
                            .icon(Icon::new(IconName::ChevronDown))
                            .accessibility_label("Mais formas de confirmar")
                            .disabled(!can_commit)
                            .dropdown_menu(move |menu, _, _| {
                                [
                                    ("Confirmar e enviar", AfterCommit::Push),
                                    ("Confirmar e sincronizar", AfterCommit::Sync),
                                ]
                                .into_iter()
                                .fold(
                                    menu,
                                    |menu, (label, then)| {
                                        let this = this.clone();
                                        menu.item(PopupMenuItem::new(label).on_click(
                                            move |_, _, cx| {
                                                this.update(cx, |this, cx| this.commit(then, cx))
                                                    .ok();
                                            },
                                        ))
                                    },
                                )
                            }),
                    ),
            )
    }
}
