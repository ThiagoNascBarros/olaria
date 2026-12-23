//! "Guardados" in the Git panel (OLARIA-058): changes put away with `git stash`.

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
    },
    div,
};
use olaria_core::{
    language::lens::ago,
    vcs::git::{Stash, StashScope},
};

use super::{DiffSource, GitEvent, GitPanel};
use crate::{assets::AppIcon, theme::ui};

impl GitPanel {
    pub fn stashes(&self) -> &[Stash] {
        &self.stashes
    }

    /// "Guardar": what is in the message field names it.
    pub(super) fn render_stash_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        let has_changes = self
            .status
            .as_ref()
            .is_some_and(|status| !status.staged.is_empty() || !status.changes.is_empty());
        let has_commits = self.status.as_ref().is_some_and(|status| status.has_commits);
        Button::new("stash")
            .outline()
            .small()
            .icon(Icon::new(AppIcon::Archive))
            .label("Guardar")
            .tooltip("Guarda as alterações para depois")
            .accessibility_label("Guardar alterações")
            .disabled(self.busy.is_some() || !has_changes || !has_commits)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                [
                    ("Guardar tudo", StashScope::Tracked),
                    ("Guardar tudo e manter preparadas", StashScope::KeepStaged),
                    ("Guardar tudo e arquivos novos", StashScope::Untracked),
                ]
                .into_iter()
                .fold(menu, |menu, (label, scope)| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            let message = this.message(cx).trim().to_owned();
                            cx.emit(GitEvent::Stash { message, scope });
                        })
                        .ok();
                    }))
                })
            })
    }

    pub(super) fn render_stashes(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.stashes.is_empty() {
            return Vec::new();
        }
        let is_open = self.stashes_open;
        let title = format!("Guardados ({})", self.stashes.len());
        let header = h_flex()
            .id("stashes")
            .aria_label(title.clone())
            .flex_none()
            .h(ui(28.))
            .px_2()
            .gap_1()
            .font_semibold()
            .child(
                Icon::new(if is_open { IconName::ChevronDown } else { IconName::ChevronRight })
                    .size(ui(12.)),
            )
            .child(title)
            .on_click(cx.listener(|this, _, _, cx| {
                this.stashes_open = !this.stashes_open;
                cx.notify();
            }))
            .test_support();
        let mut rows = vec![header.into_any_element()];
        if is_open {
            rows.extend(self.stashes.iter().map(|stash| self.render_stash(stash, cx)));
        }
        rows
    }

    fn render_stash(&self, stash: &Stash, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let is_busy = self.busy.is_some();
        let name = stash.message.clone();
        let index = stash.index;
        if self.dropping.as_deref() == Some(&*stash.hash) {
            let dropped = stash.clone();
            return h_flex()
                .flex_none()
                .min_h(ui(26.))
                .px_2()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(format!("Excluir “{name}” para sempre?")),
                )
                .child(
                    Button::new("confirm-drop")
                        .danger()
                        .xsmall()
                        .label("Excluir")
                        .accessibility_label("Confirmar exclusão do guardado")
                        .disabled(is_busy)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dropping = None;
                            cx.emit(GitEvent::DropStash(dropped.clone()));
                        })),
                )
                .child(Button::new("keep-stash").ghost().xsmall().label("Cancelar").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.dropping = None;
                        cx.notify();
                    }),
                ))
                .into_any_element();
        }
        let action = |verb: &'static str, icon, event: Option<GitEvent>| {
            let hash = stash.hash.clone();
            Button::new(SharedString::from(format!("{verb}-{index}")))
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(verb)
                .accessibility_label(format!("{verb}: {name}"))
                .disabled(is_busy)
                .on_click(cx.listener(move |this, _, _, cx| match event.clone() {
                    Some(event) => cx.emit(event),
                    None => {
                        this.dropping = Some(hash.clone());
                        cx.notify();
                    }
                }))
        };
        let shown = stash.clone();
        let place = match stash.branch.is_empty() {
            true => ago(stash.time, jiff::Timestamp::now()),
            false => format!("{}, {}", stash.branch, ago(stash.time, jiff::Timestamp::now())),
        };
        h_flex()
            .flex_none()
            .h(ui(26.))
            .pr_1()
            .child(
                h_flex()
                    .id(("stash", index))
                    .aria_label(format!("Guardado: {name}"))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px_2()
                    .gap_2()
                    .hover(|it| it.bg(cx.theme().list_hover))
                    .child(Icon::new(AppIcon::Archive).small().flex_none().text_color(muted))
                    .child(div().min_w_0().truncate().child(name.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .child(place),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(GitEvent::ShowDiff(DiffSource::Stash(shown.clone())));
                    }))
                    .test_support(),
            )
            .child(action(
                "Aplicar",
                AppIcon::ArchiveArrowBack,
                Some(GitEvent::ApplyStash(stash.clone(), false)),
            ))
            .child(action(
                "Aplicar e remover da lista",
                AppIcon::Checkmark,
                Some(GitEvent::ApplyStash(stash.clone(), true)),
            ))
            .child(action("Excluir", AppIcon::Delete, None))
            .into_any_element()
    }
}
