//! The commands above the history: the server, which commits show and the search.

use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::Input,
        menu::{DropdownMenu as _, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::vcs::git::Status;

use super::{GitEvent, GitRepositoryPanel, branches};
use crate::{
    assets::AppIcon,
    theme::ui,
    views::responsive::{WidthClass, shorten},
};

impl GitRepositoryPanel {
    pub(super) fn render_bar(
        &self,
        class: WidthClass,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let git = self.git.read(cx);
        let status = git.status().cloned().unwrap_or_default();
        let is_busy = git.is_busy();
        // Without room for the names, the icons stay, with the count and the hint.
        let is_large = class == WidthClass::Large;
        let is_compact = class == WidthClass::Compact;
        let command = |id: &'static str, icon, label: String, hint: &'static str, event| {
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::new(icon))
                .when(!label.is_empty(), |button| button.label(label))
                .tooltip(hint)
                .accessibility_label(format!("Repositório: {hint}"))
                .disabled(is_busy)
                .on_click(cx.listener(move |_, _, _, cx| {
                    let event: &GitEvent = &event;
                    cx.emit(event.clone());
                }))
        };
        let name = |label: &'static str| if is_large { label } else { "" };
        let count = |label, count| match (name(label), count) {
            (label, 0) => label.to_owned(),
            ("", count) => count.to_string(),
            (label, count) => format!("{label} {count}"),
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
        let below = self.is_below(class);
        let shows_branches = if is_compact { self.only_branches } else { self.show_branches };
        h_flex()
            .flex_none()
            .px_2()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("branches-side")
                    .ghost()
                    .small()
                    .icon(Icon::new(AppIcon::PanelLeft))
                    .selected(shows_branches)
                    .tooltip(match shows_branches {
                        true => "Ocultar as branches",
                        false => "Mostrar as branches",
                    })
                    .accessibility_label("Painel de branches")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match is_compact {
                            true => this.only_branches = !shows_branches,
                            false => this.show_branches = !shows_branches,
                        }
                        cx.notify();
                    })),
            )
            .child(command(
                "repository-fetch",
                AppIcon::CloudArrowDown,
                name("Buscar").into(),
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
                name("Sincronizar").into(),
                "Sincronizar: receber e enviar",
                GitEvent::Sync,
            ))
            .child(self.render_scope(&status, class, cx))
            .when(!is_compact, |bar| {
                bar.child(
                    Checkbox::new("first-parent")
                        .label("Primeiro pai")
                        .checked(self.first_parent)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.set_first_parent(*checked, cx);
                        })),
                )
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .justify_end()
                    .children(found.map(|text| {
                        div()
                            .id("log-matches")
                            .aria_label(text.clone())
                            .flex_none()
                            .text_color(cx.theme().muted_foreground)
                            .child(text)
                            .test_support()
                    }))
                    .child(
                        div().flex_1().min_w_0().max_w(ui(260.)).child(
                            Input::new(&self.search)
                                .id("log-search")
                                .small()
                                .aria_label("Buscar no histórico")
                                .prefix(Icon::new(IconName::Search).small())
                                .cleanable(true),
                        ),
                    ),
            )
            .children((!is_compact).then(|| {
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.details_below = Some(!below);
                        cx.notify();
                    }))
            }))
    }

    fn set_first_parent(&mut self, first_parent: bool, cx: &mut Context<Self>) {
        self.first_parent = first_parent;
        self.change_view(cx);
    }

    fn render_scope(
        &self,
        status: &Status,
        class: WidthClass,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        let all = self.all_branches;
        let name = match (&self.reference, &status.branch) {
            (Some(name), _) => branches::short_name(name).to_owned(),
            (None, Some(name)) => name.clone(),
            (None, None) => "HEAD".into(),
        };
        let label = match all {
            true if class == WidthClass::Compact => "Todas".to_owned(),
            true => "Todas as branches".to_owned(),
            false => match class {
                WidthClass::Compact => shorten(&name, 12),
                WidthClass::Medium => shorten(&name, 20),
                WidthClass::Large => format!("Branch: {}", shorten(&name, 32)),
            },
        };
        let first_parent = self.first_parent;
        Button::new("log-scope")
            .outline()
            .small()
            .label(label)
            .accessibility_label("Commits exibidos")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let scopes = [(false, "Branch selecionada"), (true, "Todas as branches")];
                let menu = scopes.into_iter().fold(menu, |menu, (value, label)| {
                    let this = this.clone();
                    menu.item(PopupMenuItem::new(label).checked(all == value).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| this.set_all_branches(value, cx)).ok();
                        },
                    ))
                });
                let this = this.clone();
                menu.separator().item(
                    PopupMenuItem::new("Só o primeiro pai").checked(first_parent).on_click(
                        move |_, _, cx| {
                            let change = |this: &mut Self, cx: &mut Context<Self>| {
                                this.set_first_parent(!first_parent, cx);
                            };
                            this.update(cx, change).ok();
                        },
                    ),
                )
            })
    }
}
