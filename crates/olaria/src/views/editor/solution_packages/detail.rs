//! The right side: the selected package, its projects and the version to install.

use std::collections::BTreeSet;

use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, Styled as _,
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
};
use olaria_core::dotnet::nuget::solution::compare;

use super::{SolutionPackagesEvent, SolutionPackagesPanel, SolutionTab};
use crate::theme::ui;

pub const MARK_PROJECTS: &str = "Marque um ou mais projetos";

impl SolutionPackagesPanel {
    /// Versions offered: what the projects use, the newest and the one found.
    fn versions(&self) -> Vec<String> {
        let mut versions: BTreeSet<String> = BTreeSet::new();
        if let Some(row) = self.selected_row() {
            versions.extend(row.per_project.values().cloned());
            versions.extend(row.latest.clone());
        }
        let found = self.selected.as_ref().and_then(|id| self.found.iter().find(|p| p.id == *id));
        versions.extend(found.map(|package| package.version.clone()));
        let mut versions: Vec<String> = versions.into_iter().collect();
        versions.sort_by(|a, b| compare(b, a));
        versions
    }

    fn render_version(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let versions = self.versions();
        let current = self.version.clone();
        let this = cx.entity();
        Button::new("versao")
            .small()
            .outline()
            .w(ui(160.))
            .justify_between()
            .label(current.clone().unwrap_or_default())
            .accessibility_label("Versão a instalar")
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for version in &versions {
                    let (this, version) = (this.clone(), version.clone());
                    let checked = current.as_ref() == Some(&version);
                    menu =
                        menu.item(PopupMenuItem::new(version.clone()).checked(checked).on_click(
                            move |_, _, cx| {
                                let version = version.clone();
                                this.update(cx, |this, cx| {
                                    this.version = Some(version);
                                    cx.notify();
                                });
                            },
                        ));
                }
                menu
            })
    }

    fn render_projects(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let row = self.selected_row().cloned();
        let muted = cx.theme().muted_foreground;
        self.projects
            .iter()
            .enumerate()
            .map(|(index, project)| {
                let file = project.file.clone();
                let version = row.as_ref().and_then(|row| row.per_project.get(&file).cloned());
                h_flex()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .child(
                        Checkbox::new(("projeto-pacote", index))
                            .checked(self.checked.contains(&file))
                            .label(project.name.clone())
                            .accessibility_label(format!("Projeto {}", project.name))
                            .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                match checked {
                                    true => this.checked.insert(file.clone()),
                                    false => this.checked.remove(&file),
                                };
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .w(ui(110.))
                            .text_sm()
                            .text_color(muted)
                            .child(version.unwrap_or_default()),
                    )
                    .into_any_element()
            })
            .collect()
    }

    pub(super) fn render_detail(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let Some(id) = self.selected.clone() else {
            return v_flex()
                .w(ui(440.))
                .p_4()
                .text_color(muted)
                .child("Escolha um pacote para ver os projetos.")
                .into_any_element();
        };
        let found = self.found.iter().find(|p| p.id == id).cloned();
        let install = self.changes_for(true);
        let uninstall = self.changes_for(false);
        let none_checked = self.checked.is_empty();
        let install_label = match self.tab {
            SolutionTab::Consolidate => "Consolidar",
            SolutionTab::Updates => "Atualizar",
            _ => "Instalar",
        };
        let install_tip = match none_checked {
            true => MARK_PROJECTS,
            false => "Aplicar a versão nos projetos marcados",
        };
        let all = self.projects.iter().all(|project| self.checked.contains(&project.file));
        v_flex()
            .w(ui(440.))
            .h_full()
            .p_4()
            .gap_3()
            .child(div().text_lg().font_semibold().child(id.clone()))
            .children(found.as_ref().map(|package| {
                v_flex().gap_1().child(div().text_sm().child(package.description.clone())).child(
                    div().text_xs().text_color(muted).child(format!("Autores: {}", package.owners)),
                )
            }))
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .bg(cx.theme().muted.opacity(0.5))
                    .rounded_md()
                    .child(
                        Checkbox::new("todos-os-projetos")
                            .checked(all)
                            .label("Projeto")
                            .accessibility_label("Marcar todos os projetos")
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                this.checked = match checked {
                                    true => this.projects.iter().map(|p| p.file.clone()).collect(),
                                    false => Default::default(),
                                };
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .w(ui(110.))
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child("Versão"),
                    ),
            )
            .child(
                v_flex().max_h(ui(260.)).overflow_y_scrollbar().children(self.render_projects(cx)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().text_sm().child("Versão:"))
                    .child(self.render_version(cx))
                    .child(div().flex_1())
                    .child(
                        Button::new("instalar-solucao")
                            .small()
                            .primary()
                            .label(install_label)
                            .tooltip(install_tip)
                            .disabled(install.is_empty() || self.busy)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(SolutionPackagesEvent::Apply(install.clone()));
                            })),
                    )
                    .child(
                        Button::new("desinstalar-solucao")
                            .small()
                            .outline()
                            .label("Desinstalar")
                            .disabled(uninstall.is_empty() || self.busy)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(SolutionPackagesEvent::Apply(uninstall.clone()));
                            })),
                    ),
            )
            .children(self.central.as_ref().map(|central| {
                let file =
                    central.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                div().text_xs().text_color(muted).child(format!("A versão é gravada em {file}."))
            }))
            .into_any_element()
    }
}
