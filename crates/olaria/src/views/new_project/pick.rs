//! Step 1, "Criar um novo projeto": recent templates on the left; search, the three filters and
//! the list on the right.

use std::ops::Range;

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, FontWeight, HighlightStyle, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledText, TestSupportExt as _,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::dotnet::templates::{
    Language, Platform, ProjectType, Template, catalog, recent::RecentTemplate,
};

use super::{NewProjectEvent, NewProjectView, chips, icon_for};
use crate::theme::{accents, editor_background, ui};

impl NewProjectView {
    pub fn set_catalog(
        &mut self,
        catalog: Result<Vec<Template>, SharedString>,
        cx: &mut Context<Self>,
    ) {
        let identity = self.template().map(|template| template.identity.clone());
        self.catalog = Some(catalog);
        self.selected = None;
        self.refilter(cx);
        // Keeps the choice; otherwise starts on the console app, as the first screen of the IDE.
        let templates = self.templates();
        let find = |wanted: &dyn Fn(&Template) -> bool| templates.iter().position(wanted);
        let index = identity
            .and_then(|identity| find(&|t| t.identity == identity))
            .or_else(|| find(&|t| t.short_name == "console" && t.language == Language::CSharp))
            .or_else(|| (!templates.is_empty()).then_some(0));
        if let Some(index) = index {
            self.select(index, cx);
        }
        cx.notify();
    }

    pub fn focus_search(&self, window: &mut gpui_kit::Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| search.focus(window, cx));
    }

    pub fn set_recents(&mut self, recents: Vec<RecentTemplate>, cx: &mut Context<Self>) {
        self.recents = recents;
        cx.notify();
    }

    fn templates(&self) -> &[Template] {
        match &self.catalog {
            Some(Ok(templates)) => templates,
            _ => &[],
        }
    }

    pub(super) fn refilter(&mut self, cx: &mut Context<Self>) {
        self.shown = catalog::filter(self.templates(), &self.query);
        cx.notify();
    }

    /// Chooses a template; the name follows it until the user types one.
    pub(super) fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(template) = self.templates().get(index).cloned() else { return };
        self.selected = Some(index);
        self.values = self.defaults(&template);
        self.dry_run = None;
        if !self.name_edited {
            self.pending_name = Some(template.suggested_name());
        }
        cx.notify();
    }

    pub(super) fn move_selection(&mut self, down: bool, cx: &mut Context<Self>) {
        let position = self
            .selected
            .and_then(|selected| self.shown.iter().position(|found| found.index == selected));
        let last = self.shown.len().saturating_sub(1);
        let next = match (position, down) {
            (None, _) => 0,
            (Some(at), true) => (at + 1).min(last),
            (Some(at), false) => at.saturating_sub(1),
        };
        if let Some(found) = self.shown.get(next) {
            self.select(found.index, cx);
        }
    }

    fn clear_filters(&mut self, window: &mut gpui_kit::Window, cx: &mut Context<Self>) {
        self.query = Default::default();
        self.search.update(cx, |search, cx| search.set_value("", window, cx));
        self.refilter(cx);
    }

    fn render_recents(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let templates = self.templates();
        let rows: Vec<AnyElement> = self
            .recents
            .iter()
            .filter_map(|recent| {
                let index = templates.iter().position(|t| t.identity == recent.identity)?;
                let template = &templates[index];
                let identity = recent.identity.clone();
                let pinned = recent.pinned;
                let (pin_id, forget_id) = (identity.clone(), identity.clone());
                let label = format!("{} {}", template.name, template.language.label());
                Some(
                    h_flex()
                        .id(SharedString::from(format!("recent-{identity}")))
                        .w_full()
                        .h(ui(36.))
                        .px_2()
                        .gap_2()
                        .rounded(cx.theme().radius)
                        .hover(|row| row.bg(cx.theme().accent))
                        .when(self.selected == Some(index), |row| row.bg(cx.theme().accent))
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            this.select(index, cx);
                            if event.click_count() == 2 {
                                this.next(cx);
                            }
                        }))
                        .child(Icon::new(icon_for(template)).text_color(accents(cx).teal))
                        .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                        .child(
                            Button::new(SharedString::from(format!("pin-{identity}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(match pinned {
                                    true => crate::assets::AppIcon::Unpin,
                                    false => crate::assets::AppIcon::Pin,
                                }))
                                .tooltip(match pinned {
                                    true => "Desafixar",
                                    false => "Fixar na lista",
                                })
                                .accessibility_label(format!(
                                    "{} {label}",
                                    if pinned { "Desafixar" } else { "Fixar" }
                                ))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(NewProjectEvent::Pin {
                                        identity: pin_id.clone(),
                                        pinned: !pinned,
                                    });
                                })),
                        )
                        .child(
                            Button::new(SharedString::from(format!("forget-{identity}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Close).text_color(muted))
                                .tooltip("Remover da lista")
                                .accessibility_label(format!("Remover {label} da lista"))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(NewProjectEvent::ForgetRecent(forget_id.clone()));
                                })),
                        )
                        .into_any_element(),
                )
            })
            .collect();
        v_flex()
            .w(ui(380.))
            .flex_none()
            .gap_2()
            .child(div().text_base().font_semibold().child("Modelos de projeto recentes"))
            .when(rows.is_empty(), |column| {
                column.child(
                    div()
                        .text_color(muted)
                        .whitespace_normal()
                        .child("Os modelos que você usar aparecem aqui."),
                )
            })
            .children(rows)
            .into_any_element()
    }

    fn render_filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let templates = self.templates();
        let this = cx.entity();
        let language = self.query.language;
        let platform = self.query.platform;
        let kind = self.query.project_type;
        let languages = catalog::languages(templates);
        let platforms = catalog::platforms(templates);
        let kinds = catalog::project_types(templates);

        let menu_button = |id: &'static str, label: String| {
            Button::new(id).outline().min_w(ui(180.)).justify_between().label(label)
        };
        let language_this = this.clone();
        let platform_this = this.clone();
        let kind_this = this.clone();
        h_flex()
            .gap_2()
            .child(
                menu_button(
                    "filter-language",
                    language.map_or("Todas as linguagens".into(), |l| l.label().to_owned()),
                )
                .accessibility_label("Linguagem")
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    let all: Vec<Option<Language>> =
                        std::iter::once(None).chain(languages.iter().copied().map(Some)).collect();
                    for value in all {
                        let this = language_this.clone();
                        let label = value.map_or("Todas as linguagens", Language::label);
                        menu = menu.item(
                            PopupMenuItem::new(label).checked(value == language).on_click(
                                move |_, _, cx| {
                                    this.update(cx, |this, cx| {
                                        this.query.language = value;
                                        this.refilter(cx);
                                    });
                                },
                            ),
                        );
                    }
                    menu
                }),
            )
            .child(
                menu_button(
                    "filter-platform",
                    platform.map_or("Todas as plataformas".into(), |p| p.label().to_owned()),
                )
                .accessibility_label("Plataforma")
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    let all: Vec<Option<Platform>> =
                        std::iter::once(None).chain(platforms.iter().copied().map(Some)).collect();
                    for value in all {
                        let this = platform_this.clone();
                        let label = value.map_or("Todas as plataformas", Platform::label);
                        menu = menu.item(
                            PopupMenuItem::new(label).checked(value == platform).on_click(
                                move |_, _, cx| {
                                    this.update(cx, |this, cx| {
                                        this.query.platform = value;
                                        this.refilter(cx);
                                    });
                                },
                            ),
                        );
                    }
                    menu
                }),
            )
            .child(
                menu_button(
                    "filter-kind",
                    kind.map_or("Todos os tipos de projeto".into(), |k| k.label().to_owned()),
                )
                .accessibility_label("Tipo de projeto")
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    let all: Vec<Option<ProjectType>> =
                        std::iter::once(None).chain(kinds.iter().copied().map(Some)).collect();
                    for value in all {
                        let this = kind_this.clone();
                        let label = value.map_or("Todos os tipos de projeto", ProjectType::label);
                        menu =
                            menu.item(PopupMenuItem::new(label).checked(value == kind).on_click(
                                move |_, _, cx| {
                                    this.update(cx, |this, cx| {
                                        this.query.project_type = value;
                                        this.refilter(cx);
                                    });
                                },
                            ));
                    }
                    menu
                }),
            )
            .child(div().flex_1())
            .when(!self.query.is_default(), |row| {
                row.child(
                    Button::new("clear-filters").ghost().label("Limpar tudo").on_click(
                        cx.listener(|this, _, window, cx| this.clear_filters(window, cx)),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let templates = self.templates();
        let list = v_flex().id("template-list").flex_1().min_h_0().gap_px();
        let list = match &self.catalog {
            None => list.child(
                h_flex()
                    .p_4()
                    .gap_2()
                    .text_color(muted)
                    .child(Spinner::new())
                    .child("Lendo os modelos instalados..."),
            ),
            Some(Err(error)) => {
                list.child(div().p_4().text_color(cx.theme().danger).child(error.clone()))
            }
            Some(Ok(_)) if self.shown.is_empty() => list.child(
                div()
                    .id("template-none")
                    .p_4()
                    .text_color(muted)
                    .aria_label("Nenhum modelo corresponde aos critérios de pesquisa.")
                    .test_support()
                    .child("Nenhum modelo corresponde aos critérios de pesquisa."),
            ),
            Some(Ok(_)) => list.children(self.shown.iter().map(|found| {
                let index = found.index;
                let template = &templates[index];
                let selected = self.selected == Some(index);
                let label = format!("{} {}", template.name, template.language.label());
                div()
                    .id(SharedString::from(format!("template-{}", template.identity)))
                    .w_full()
                    .p_3()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(match selected {
                        true => cx.theme().primary,
                        false => gpui_kit::transparent_black(),
                    })
                    .when(selected, |row| row.bg(cx.theme().accent))
                    .hover(|row| row.bg(cx.theme().accent))
                    .aria_label(label)
                    .test_support()
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        this.select(index, cx);
                        if event.click_count() == 2 {
                            this.next(cx);
                        }
                    }))
                    .child(
                        h_flex()
                            .items_start()
                            .gap_3()
                            .child(
                                Icon::new(icon_for(template))
                                    .size(ui(32.))
                                    .text_color(accents(cx).teal),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(marked(&template.name, &found.name, true, cx))
                                    .child(div().text_color(muted).line_clamp(2).child(marked(
                                        &template.description,
                                        &found.description,
                                        false,
                                        cx,
                                    )))
                                    .child(chips(template, cx)),
                            ),
                    )
                    .into_any_element()
            })),
        };
        list.overflow_y_scrollbar().into_any_element()
    }

    pub(super) fn render_pick(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        h_flex()
            .size_full()
            .items_start()
            .gap_10()
            .child(self.render_recents(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w(ui(480.))
                    .h_full()
                    .gap_3()
                    .child(
                        Input::new(&self.search)
                            .id("template-search")
                            .aria_label("Pesquisar modelos")
                            .bg(editor_background(cx))
                            .prefix(Icon::new(IconName::Search).small().text_color(muted)),
                    )
                    .child(self.render_filters(cx))
                    .child(self.render_list(cx)),
            )
            .into_any_element()
    }
}

/// `text` with the found parts in the accent color, as the search of Visual Studio.
fn marked(text: &str, ranges: &[Range<usize>], bold: bool, cx: &App) -> AnyElement {
    let style = HighlightStyle {
        color: Some(cx.theme().primary),
        font_weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    let highlights = ranges.iter().map(|range| (range.clone(), style)).collect::<Vec<_>>();
    div()
        .when(bold, |text| text.font_semibold())
        .child(StyledText::new(SharedString::from(text.to_owned())).with_highlights(highlights))
        .into_any_element()
}
