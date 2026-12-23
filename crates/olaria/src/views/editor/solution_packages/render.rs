//! The header, the tabs and the list on the left.

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _, Toggle},
        checkbox::Checkbox,
        h_flex,
        input::Input,
        menu::{DropdownMenu as _, PopupMenuItem},
        resizable::{h_resizable, resizable_panel},
        scroll::ScrollableElement as _,
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::dotnet::nuget::solution::{self, SolutionPackageRow};

use super::{SolutionPackagesEvent, SolutionPackagesPanel, SolutionTab};
use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
    views::arrangement::{pane, remember},
};

/// What a row of the list shows.
struct Line {
    id: String,
    version: String,
    details: String,
    vulnerable: bool,
}

impl SolutionPackagesPanel {
    fn render_tab(&self, tab: SolutionTab, label: String, cx: &mut Context<Self>) -> AnyElement {
        let id: &'static str = match tab {
            SolutionTab::Browse => "aba-procurar",
            SolutionTab::Installed => "aba-instalados",
            SolutionTab::Updates => "aba-atualizacoes",
            SolutionTab::Consolidate => "aba-consolidar",
        };
        Toggle::new(id)
            .small()
            .label(label)
            .checked(self.tab == tab && !self.showing_sources)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_tab(tab, cx);
                this.select(None, cx);
                if tab == SolutionTab::Browse {
                    this.search(cx);
                }
            }))
            .into_any_element()
    }

    fn render_source_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let names: Vec<String> =
            self.sources.iter().filter(|s| s.enabled).map(|s| s.name.clone()).collect();
        let current = self.source.clone();
        let this = cx.entity();
        Button::new("fonte")
            .small()
            .outline()
            .label(current.clone().unwrap_or_else(|| "Todas".into()))
            .accessibility_label("Fonte de pacotes")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let choice = |name: Option<String>, label: String| {
                    let this = this.clone();
                    let checked = name == current;
                    PopupMenuItem::new(label).checked(checked).on_click(move |_, _, cx| {
                        let name = name.clone();
                        this.update(cx, |this, cx| {
                            this.source = name;
                            this.search(cx);
                        });
                    })
                };
                let mut menu = menu.item(choice(None, "Todas".into()));
                for name in &names {
                    menu = menu.item(choice(Some(name.clone()), name.clone()));
                }
                menu
            })
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let updates = solution::updates(&self.rows).len();
        let consolidate = solution::to_consolidate(&self.rows).len();
        let mut tabs = vec![
            self.render_tab(SolutionTab::Browse, "Procurar".into(), cx),
            self.render_tab(SolutionTab::Installed, "Instalados".into(), cx),
            self.render_tab(SolutionTab::Updates, format!("Atualizações ({updates})"), cx),
        ];
        // With central management every project has the same version.
        if self.central.is_none() {
            tabs.push(self.render_tab(
                SolutionTab::Consolidate,
                format!("Consolidar ({consolidate})"),
                cx,
            ));
        }
        let settings = Button::new("fontes")
            .small()
            .ghost()
            .icon(Icon::new(AppIcon::Wrench).small())
            .accessibility_label("Fontes de pacotes")
            .tooltip("Fontes de pacotes")
            .on_click(cx.listener(|this, _, _, cx| {
                this.showing_sources = !this.showing_sources;
                cx.notify();
            }));
        let busy = self.loading || self.searching || self.busy;
        v_flex()
            .flex_none()
            .px_3()
            .pt_3()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .children(tabs)
                    .child(div().flex_1())
                    .child(div().text_sm().text_color(cx.theme().muted_foreground).child("Fonte:"))
                    .child(self.render_source_list(cx))
                    .child(settings),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div().w(ui(360.)).child(
                            Input::new(&self.query)
                                .id("solution-package-query")
                                .aria_label("Pesquisar pacotes da solução")
                                .prefix(Icon::new(IconName::Search).small()),
                        ),
                    )
                    .child(
                        Checkbox::new("pre-lancamento")
                            .label("Incluir pré-lançamento")
                            .checked(self.prerelease)
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.prerelease = *checked;
                                cx.emit(SolutionPackagesEvent::Refresh { prerelease: *checked });
                                this.search(cx);
                            })),
                    )
                    .when(self.central.is_some(), |bar| {
                        bar.child(
                            div().text_xs().text_color(cx.theme().muted_foreground).child(
                                "Gerenciamento central de pacotes (Directory.Packages.props)",
                            ),
                        )
                    })
                    .when(busy, |bar| bar.child(Spinner::new().small())),
            )
    }

    fn lines(&self, cx: &App) -> Vec<Line> {
        if self.tab == SolutionTab::Browse {
            return self
                .found
                .iter()
                .map(|package| Line {
                    id: package.id.clone(),
                    version: package.version.clone(),
                    details: package.description.clone(),
                    vulnerable: false,
                })
                .collect();
        }
        let line = |row: &SolutionPackageRow| {
            let version = match (self.tab, &row.latest) {
                (SolutionTab::Updates, Some(latest)) => {
                    format!("{} → {latest}", row.highest().unwrap_or_default())
                }
                _ => row.shown_version(),
            };
            let count = row.per_project.len();
            let details = match count {
                1 => "1 projeto".to_owned(),
                _ => format!("{count} projetos"),
            };
            Line { id: row.id.clone(), version, details, vulnerable: row.is_vulnerable() }
        };
        self.listed(cx).iter().map(line).collect()
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let lines = self.lines(cx);
        let muted = cx.theme().muted_foreground;
        let accent = cx.theme().accent;
        let updates = self.tab == SolutionTab::Updates;
        let rows: Vec<AnyElement> = lines
            .into_iter()
            .enumerate()
            .map(|(index, line)| {
                let selected = self.selected.as_ref() == Some(&line.id);
                let id = line.id.clone();
                let marked = self.marked.contains(&line.id);
                let mark = updates.then(|| {
                    let id = line.id.clone();
                    Checkbox::new(("marcar", index))
                        .checked(marked)
                        .accessibility_label(format!("Marcar {}", line.id))
                        .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                            match checked {
                                true => this.marked.insert(id.clone()),
                                false => this.marked.remove(&id),
                            };
                            cx.notify();
                        }))
                });
                h_flex()
                    .id(("pacote-solucao", index))
                    .aria_label(line.id.clone())
                    .test_support()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .when(selected, |row| row.bg(accent))
                    .on_click(cx.listener(move |this, _, _, cx| this.select(Some(id.clone()), cx)))
                    .children(mark)
                    .child(Icon::new(AppIcon::Cube).size(ui(22.)).text_color(cx.theme().primary))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(div().font_semibold().child(line.id.clone()))
                                    .when(line.vulnerable, |row| {
                                        row.child(
                                            Icon::new(AppIcon::Warning)
                                                .xsmall()
                                                .text_color(cx.theme().danger),
                                        )
                                    }),
                            )
                            .child(
                                div().truncate().text_xs().text_color(muted).child(line.details),
                            ),
                    )
                    .child(div().text_sm().text_color(muted).child(line.version))
                    .into_any_element()
            })
            .collect();
        let all_marked = updates && !rows.is_empty() && self.marked.len() == rows.len();
        let toolbar = updates.then(|| {
            let changes = self.update_marked();
            h_flex()
                .px_3()
                .py_2()
                .gap_3()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    Checkbox::new("selecionar-todos")
                        .label("Selecionar todos os pacotes")
                        .checked(all_marked)
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            this.marked = match checked {
                                true => this.listed(cx).into_iter().map(|row| row.id).collect(),
                                false => Default::default(),
                            };
                            cx.notify();
                        })),
                )
                .child(div().flex_1())
                .child(
                    Button::new("atualizar-marcados")
                        .small()
                        .primary()
                        .label("Atualizar")
                        .accessibility_label("Atualizar os pacotes marcados")
                        .disabled(changes.is_empty() || self.busy)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SolutionPackagesEvent::Apply(changes.clone()));
                        })),
                )
        });
        let empty: Option<SharedString> = match (rows.is_empty(), self.tab) {
            (false, _) => None,
            (true, SolutionTab::Browse) => None,
            (true, _) if self.loading => Some("Lendo os pacotes dos projetos...".into()),
            (true, SolutionTab::Updates) => Some("Todos os pacotes estão atualizados.".into()),
            (true, SolutionTab::Consolidate) => {
                Some("Nenhum pacote com versões diferentes.".into())
            }
            (true, _) => Some("Nenhum pacote instalado na solução.".into()),
        };
        v_flex()
            .size_full()
            .children(toolbar)
            .children(
                self.message
                    .clone()
                    .or(empty)
                    .map(|message| div().px_4().py_3().text_color(muted).child(message)),
            )
            .child(v_flex().flex_1().min_h_0().overflow_y_scrollbar().children(rows))
    }
}

impl Render for SolutionPackagesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.showing_sources {
            true => self.render_sources(cx).into_any_element(),
            false => div()
                .flex_1()
                .min_h_0()
                .child(
                    h_resizable("packages-panes")
                        .child(resizable_panel().child(self.render_list(cx)))
                        .child(
                            pane("packages.detail", 440., 280.0..800., cx)
                                .child(self.render_detail(cx)),
                        )
                        .on_resize(remember([None, Some("packages.detail")])),
                )
                .into_any_element(),
        };
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(self.render_header(cx))
            .child(div().mt_2().h(ui(1.)).bg(cx.theme().border))
            .child(body)
    }
}
