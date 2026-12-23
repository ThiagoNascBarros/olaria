//! The Git panel outside a repository, where one can be created, and a push the server refused
//! (OLARIA-061).

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
};

use super::{GitEvent, GitPanel};
use crate::{assets::AppIcon, views::pull_requests::PullsPage};

/// Choices of "Criar repositório".
pub(super) struct NewRepository {
    /// .NET's `.gitignore`, from the SDK.
    ignore: bool,
    commit: bool,
}

impl Default for NewRepository {
    fn default() -> Self {
        Self { ignore: true, commit: true }
    }
}

const TEMPLATES: [(bool, &str); 2] = [(true, ".NET (do SDK)"), (false, "Nenhum")];

impl GitPanel {
    pub(super) fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(problem) = self.problem.clone() {
            return div().p_3().text_color(cx.theme().danger).child(problem).into_any_element();
        }
        let NewRepository { ignore, commit } = self.new_repository;
        let is_busy = self.busy.is_some();
        let this = cx.weak_entity();
        let template = TEMPLATES.iter().find(|(value, _)| *value == ignore);
        let template = Button::new("ignore-template")
            .outline()
            .small()
            .label(template.map_or("", |(_, label)| label))
            .accessibility_label("Modelo de .gitignore")
            .disabled(is_busy)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                TEMPLATES.into_iter().fold(menu, |menu, (value, label)| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::new(label).checked(value == ignore).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                this.new_repository.ignore = value;
                                cx.notify();
                            })
                            .ok();
                        },
                    ))
                })
            });
        v_flex()
            .p_3()
            .gap_3()
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child("Esta solução não está em um repositório Git."),
            )
            .child(h_flex().gap_2().child(".gitignore").child(template))
            .child(Checkbox::new("first-commit").label("Commit inicial").checked(commit).on_click(
                cx.listener(|this, checked: &bool, _, cx| {
                    this.new_repository.commit = *checked;
                    cx.notify();
                }),
            ))
            .child(
                h_flex().child(
                    Button::new("create-repository")
                        .primary()
                        .small()
                        .label("Criar repositório")
                        .disabled(is_busy)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(GitEvent::Create { ignore, commit });
                        })),
                ),
            )
            .into_any_element()
    }

    pub(super) fn render_rejected(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let text = "O remoto tem commits que você não tem.";
        v_flex()
            .p_2()
            .gap_2()
            .border_1()
            .border_color(cx.theme().warning)
            .rounded(cx.theme().radius)
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Icon::new(AppIcon::Warning)
                            .small()
                            .flex_none()
                            .text_color(cx.theme().warning),
                    )
                    .child(
                        div()
                            .id("push-rejected")
                            .aria_label(text)
                            .flex_1()
                            .min_w_0()
                            .font_semibold()
                            .child(text)
                            .test_support(),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("pull-and-push")
                            .primary()
                            .xsmall()
                            .label("Puxar e enviar de novo")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(GitEvent::Sync))),
                    )
                    .child(
                        Button::new("dismiss-rejected")
                            .ghost()
                            .xsmall()
                            .label("Agora não")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.rejected = false;
                                cx.notify();
                            })),
                    ),
            )
    }

    /// Only while the branch that was sent is the current one.
    pub(super) fn render_pull_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let branch = self.pull_offer.clone()?;
        if self.busy.is_some() || self.status()?.branch.as_ref() != Some(&branch) {
            return None;
        }
        let text = format!("“{branch}” foi enviada.");
        let create =
            Button::new("offer-pull").primary().xsmall().label("Criar uma pull request").on_click(
                cx.listener(|this, _, _, cx| {
                    this.pull_offer = None;
                    cx.emit(GitEvent::ShowPulls(PullsPage::New));
                    cx.notify();
                }),
            );
        let decline = Button::new("decline-pull")
            .ghost()
            .xsmall()
            .label("Agora não")
            .accessibility_label("Não criar pull request agora")
            .on_click(cx.listener(|this, _, _, cx| {
                this.declined.extend(this.pull_offer.take());
                cx.notify();
            }));
        let block = v_flex()
            .p_2()
            .gap_2()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .child(
                h_flex()
                    .gap_2()
                    .child(Icon::new(AppIcon::BranchRequest).small().flex_none())
                    .child(div().flex_1().min_w_0().child(text)),
            )
            .child(h_flex().gap_2().child(create).child(decline));
        Some(block.into_any_element())
    }
}
