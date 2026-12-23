//! How Class View and the Object Browser draw.

use std::ops::Range;

use gpui_kit::{
    ClickEvent, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::Button,
        h_flex,
        input::Input,
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    uniform_list,
};
use olaria_core::language::api_tree::RowKind;

use super::{ApiBrowser, ApiScope, ApiView};
use crate::{
    assets::AppIcon,
    theme::{accents, editor_background, ui},
    views::go_to_all::symbol_icon,
};

impl ApiBrowser {
    pub(super) fn title_text(&self) -> &'static str {
        match self.view {
            ApiView::Classes => "Exibição de Classes",
            ApiView::Objects => "Pesquisador de Objetos",
        }
    }

    fn render_row(&self, at: usize, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let row = self.rows.get(at)?;
        let colors = accents(cx);
        let muted = cx.theme().muted_foreground;
        let (icon, color) = match row.kind {
            RowKind::Project => (Some(AppIcon::Project), colors.teal),
            RowKind::Library => (Some(AppIcon::Library), colors.clay),
            RowKind::Namespace => (Some(AppIcon::Braces), muted),
            RowKind::Type(kind) => (Some(symbol_icon(kind)), colors.teal),
            RowKind::Folder => (Some(AppIcon::Folder), colors.amber),
            RowKind::Unknown => (Some(AppIcon::Box), muted),
            RowKind::Note => (None, muted),
        };
        let toggle = h_flex().id(("api-toggle", at)).flex_none().size(ui(16.)).justify_center();
        let toggle = match row.expandable {
            true => {
                let (word, chevron) = match row.expanded {
                    true => ("Recolher", IconName::ChevronDown),
                    false => ("Expandir", IconName::ChevronRight),
                };
                toggle
                    .aria_label(format!("{word} {}", row.label))
                    .child(Icon::new(chevron).size(ui(12.)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle(at, cx);
                    }))
                    .test_support()
                    .into_any_element()
            }
            false => toggle.into_any_element(),
        };
        let selected = self.selected.as_ref() == Some(&row.id);
        let is_type = row.target.is_some();
        Some(
            h_flex()
                .id(("api-row", at))
                .aria_label(format!("API: {}", row.label))
                .w_full()
                .h(ui(24.))
                .pl(ui(8. + 16. * row.depth as f32))
                .pr_2()
                .gap_1()
                .when(selected, |line| line.bg(cx.theme().list_active))
                .when(!selected, |line| line.hover(|it| it.bg(cx.theme().list_hover)))
                .child(toggle)
                .children(icon.map(|it| Icon::new(it).small().text_color(color).flex_none()))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(row.kind == RowKind::Note, |text| text.text_color(muted))
                        .child(row.label.clone()),
                )
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.focus_handle.focus(window, cx);
                    this.select(at, cx);
                    if event.click_count() == 2 {
                        match is_type {
                            true => this.open(None, cx),
                            false => this.toggle(at, cx),
                        }
                    }
                }))
                .test_support(),
        )
    }

    fn render_member(&self, at: usize, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let member = self.members.get(at)?;
        let selected = self.member == Some(at);
        Some(
            h_flex()
                .id(("api-member", at))
                .aria_label(format!("Membro: {}", member.label))
                .w_full()
                .h(ui(24.))
                .px_2()
                .gap_1()
                .when(selected, |line| line.bg(cx.theme().list_active))
                .when(!selected, |line| line.hover(|it| it.bg(cx.theme().list_hover)))
                .child(
                    Icon::new(symbol_icon(member.kind))
                        .small()
                        .text_color(accents(cx).teal)
                        .flex_none(),
                )
                .child(div().min_w_0().truncate().child(member.label.clone()))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.focus_handle.focus(window, cx);
                    this.member = Some(at);
                    cx.notify();
                    if event.click_count() == 2 {
                        this.open(Some(at), cx);
                    }
                }))
                .test_support(),
        )
    }

    fn render_tree(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let empty = self.rows.is_empty().then(|| {
            div().p_3().text_color(cx.theme().muted_foreground).child(match self.tree.query() {
                "" => "Nenhum projeto C# na solução.",
                _ if self.is_reading() => "Procurando...",
                _ => "Nenhum resultado.",
            })
        });
        div()
            .relative()
            .size_full()
            .children(empty)
            .child(
                uniform_list(
                    "api-rows",
                    self.rows.len(),
                    cx.processor(|this, range: Range<usize>, _, cx| {
                        range.filter_map(|at| this.render_row(at, cx)).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            )
            .vertical_scrollbar(&self.scroll)
    }

    fn render_members(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div()
            .relative()
            .size_full()
            .child(
                uniform_list(
                    "api-members",
                    self.members.len(),
                    cx.processor(|this, range: Range<usize>, _, cx| {
                        range.filter_map(|at| this.render_member(at, cx)).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.member_scroll)
                .size_full(),
            )
            .vertical_scrollbar(&self.member_scroll)
    }

    /// The signature, where it is and what it does.
    fn render_description(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let it = self.shown_type()?;
        let member = self.member.and_then(|at| self.members.get(at));
        let (signature, summary, of) = match member {
            Some(member) => {
                let of = format!("Membro de {}", it.full_name());
                (&member.signature, &member.summary, of)
            }
            None => {
                let of = match it.namespace.as_str() {
                    "" => "Fora de namespaces".to_owned(),
                    namespace => format!("Membro de {namespace}"),
                };
                (&it.signature, &it.summary, of)
            }
        };
        let summary = (!summary.is_empty()).then(|| format!("Resumo: {summary}"));
        Some(
            v_flex()
                .id("api-description")
                .size_full()
                .p_3()
                .gap_2()
                .overflow_y_scroll()
                .child(
                    div()
                        .id("api-signature")
                        .aria_label(signature.clone())
                        .font_family(cx.theme().mono_font_family.clone())
                        .child(signature.clone())
                        .test_support(),
                )
                .child(div().text_color(cx.theme().muted_foreground).child(of))
                .children(summary.map(|text| {
                    div().id("api-summary").aria_label(text.clone()).child(text).test_support()
                }))
                .child(
                    h_flex().child(
                        Button::new("api-open")
                            .small()
                            .outline()
                            .label("Ir para definição")
                            .on_click(cx.listener(|this, _, _, cx| this.open(this.member, cx))),
                    ),
                ),
        )
    }

    fn render_scope(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (this, current) = (cx.weak_entity(), self.scope);
        h_flex()
            .flex_none()
            .gap_2()
            .child(div().text_color(cx.theme().muted_foreground).child("Procurar em:"))
            .child(
                Button::new("api-scope")
                    .small()
                    .outline()
                    .label(current.label())
                    .accessibility_label(format!("Procurar em: {}", current.label()))
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu, _, _| {
                        for scope in [ApiScope::Solution, ApiScope::Everything] {
                            let this = this.clone();
                            menu = menu.item(
                                PopupMenuItem::new(scope.label())
                                    .checked(scope == current)
                                    .on_click(move |_, _, cx| {
                                        this.update(cx, |this, cx| this.set_scope(scope, cx)).ok();
                                    }),
                            );
                        }
                        menu
                    }),
            )
    }
}

impl Render for ApiBrowser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let label = match self.view {
            ApiView::Classes => "Pesquisar na Exibição de Classes",
            ApiView::Objects => "Pesquisar no Pesquisador de Objetos",
        };
        let search = Input::new(&self.search)
            .id("api-search")
            .small()
            .aria_label(label)
            .prefix(Icon::new(IconName::Search).small())
            .cleanable(true);
        let bar = h_flex().flex_none().p_1().gap_2().border_b_1().border_color(border);
        let tree = self.render_tree(cx);
        let members = self.render_members(cx);
        let root = v_flex()
            .id("api-browser")
            .key_context("ApiBrowser")
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key));
        match self.view {
            ApiView::Classes => root
                .child(bar.child(search))
                .child(div().flex_1().min_h_0().child(tree))
                .child(div().h_2_5().flex_none().border_t_1().border_color(border).child(members)),
            ApiView::Objects => root
                .child(
                    bar.child(self.render_scope(cx))
                        .child(div().flex_1())
                        .child(div().w(ui(320.)).child(search)),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .items_start()
                        .child(div().w_2_5().h_full().child(tree))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .border_l_1()
                                .border_color(border)
                                .child(div().flex_1().min_h_0().child(members))
                                .child(
                                    div()
                                        .h_1_3()
                                        .flex_none()
                                        .border_t_1()
                                        .border_color(border)
                                        .children(self.render_description(cx)),
                                ),
                        ),
                ),
        }
    }
}
