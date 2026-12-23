//! The commands above the history: the server, which commits show and the search.

use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::Input,
        menu::{DropdownMenu as _, PopupMenuItem},
    },
    div,
};
use olaria_core::vcs::git::Status;

use super::{GitEvent, GitRepositoryPanel, branches};
use crate::{assets::AppIcon, theme::ui};

impl GitRepositoryPanel {
    pub(super) fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let git = self.git.read(cx);
        let status = git.status().cloned().unwrap_or_default();
        let is_busy = git.is_busy();
        let command = |id: &'static str, icon, label: String, hint: &'static str, event| {
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::new(icon))
                .label(label)
                .tooltip(hint)
                .accessibility_label(format!("Repositório: {hint}"))
                .disabled(is_busy)
                .on_click(cx.listener(move |_, _, _, cx| {
                    let event: &GitEvent = &event;
                    cx.emit(event.clone());
                }))
        };
        let count = |label: &str, count| match count {
            0 => label.to_owned(),
            count => format!("{label} {count}"),
        };
        let push = match status.upstream {
            Some(_) => "Enviar ao servidor",
            None => "Publicar a branch",
        };
        let found = self.matches.as_ref().map(|found| match (found.len(), self.current_match()) {
            (0, _) => "Nenhum commit".to_owned(),
            (1, None) => "1 commit".to_owned(),
            (count, None) => format!("{count} commits"),
            (count, Some(at)) => format!("{} de {count}", at + 1),
        });
        let below = self.details_below;
        h_flex()
            .flex_none()
            .px_2()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(command(
                "repository-fetch",
                AppIcon::CloudArrowDown,
                "Buscar".into(),
                "Buscar novidades do servidor",
                GitEvent::Fetch,
            ))
            .child(command(
                "repository-pull",
                AppIcon::ArrowDown,
                count("Receber", status.behind),
                "Receber do servidor",
                GitEvent::Pull,
            ))
            .child(command(
                "repository-push",
                AppIcon::ArrowUp,
                count("Enviar", status.ahead),
                push,
                GitEvent::Push,
            ))
            .child(command(
                "repository-sync",
                AppIcon::ArrowUpDown,
                "Sincronizar".into(),
                "Sincronizar: receber e enviar",
                GitEvent::Sync,
            ))
            .child(self.render_scope(&status, cx))
            .child(
                Checkbox::new("first-parent")
                    .label("Primeiro pai")
                    .checked(self.first_parent)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.first_parent = *checked;
                        this.change_view(cx);
                    })),
            )
            .child(div().flex_1())
            .children(found.map(|text| {
                div()
                    .id("log-matches")
                    .aria_label(text.clone())
                    .text_color(cx.theme().muted_foreground)
                    .child(text)
                    .test_support()
            }))
            .child(
                div().w(ui(260.)).child(
                    Input::new(&self.search)
                        .id("log-search")
                        .small()
                        .aria_label("Buscar no histórico")
                        .prefix(Icon::new(IconName::Search).small())
                        .cleanable(true),
                ),
            )
            .child(
                Button::new("details-side")
                    .ghost()
                    .small()
                    .icon(Icon::new(match below {
                        true => AppIcon::SplitVertical,
                        false => AppIcon::PanelBottom,
                    }))
                    .tooltip(match below {
                        true => "Detalhes à direita",
                        false => "Detalhes embaixo",
                    })
                    .accessibility_label("Mudar o lugar dos detalhes")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.details_below = !this.details_below;
                        cx.notify();
                    })),
            )
    }

    fn render_scope(&self, status: &Status, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        let all = self.all_branches;
        let name = match (&self.reference, &status.branch) {
            (Some(name), _) => branches::short_name(name).to_owned(),
            (None, Some(name)) => name.clone(),
            (None, None) => "HEAD".into(),
        };
        let label = match all {
            true => "Todas as branches".to_owned(),
            false => format!("Branch: {name}"),
        };
        Button::new("log-scope")
            .outline()
            .small()
            .label(label)
            .accessibility_label("Commits exibidos")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                [(false, "Branch selecionada"), (true, "Todas as branches")].into_iter().fold(
                    menu,
                    |menu, (value, label)| {
                        let this = this.clone();
                        menu.item(PopupMenuItem::new(label).checked(all == value).on_click(
                            move |_, _, cx| {
                                this.update(cx, |this, cx| this.set_all_branches(value, cx)).ok();
                            },
                        ))
                    },
                )
            })
    }
}
