//! "Gerenciador de Referências": the projects a project references and the assemblies it adds,
//! as in Visual Studio. A dialog, since it is a multiple choice with OK and Cancel.

use std::path::{Path, PathBuf};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::dotnet::dependencies::references::ReferenceChanges;

use crate::{
    assets::AppIcon,
    theme::{accents, ui},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceTab {
    Projects,
    Browse,
}

/// A project of the solution the project could reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectChoice {
    pub name: String,
    pub file: PathBuf,
    /// Shown relative to the solution.
    pub shown_path: String,
    /// Already referenced when the dialog opened.
    pub referenced: bool,
    /// Why it cannot be chosen, such as a reference cycle.
    pub blocked: Option<SharedString>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceManagerEvent {
    /// "Procurar...": the workspace asks for `.dll` files and passes them to `add_assemblies`.
    Browse,
}

pub struct ReferenceManager {
    tab: ReferenceTab,
    projects: Vec<ProjectChoice>,
    checked: Vec<bool>,
    /// Assemblies chosen with "Procurar...", added on OK.
    assemblies: Vec<PathBuf>,
    search: Entity<InputState>,
    _subscription: Subscription,
}

impl EventEmitter<ReferenceManagerEvent> for ReferenceManager {}

impl ReferenceManager {
    pub fn new(
        projects: Vec<ProjectChoice>,
        tab: ReferenceTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar projetos"));
        let subscription = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let checked = projects.iter().map(|project| project.referenced).collect();
        Self { tab, projects, checked, assemblies: Vec::new(), search, _subscription: subscription }
    }

    pub fn tab(&self) -> ReferenceTab {
        self.tab
    }

    pub fn set_tab(&mut self, tab: ReferenceTab, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.notify();
    }

    /// Checks or unchecks a project; a blocked one stays as it is.
    pub fn set_checked(&mut self, file: &Path, checked: bool, cx: &mut Context<Self>) {
        let Some(index) = self.projects.iter().position(|project| project.file == file) else {
            return;
        };
        if self.projects[index].blocked.is_none() {
            self.checked[index] = checked;
            cx.notify();
        }
    }

    pub fn add_assemblies(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            if !self.assemblies.contains(&path) {
                self.assemblies.push(path);
            }
        }
        self.tab = ReferenceTab::Browse;
        cx.notify();
    }

    /// What OK writes: the projects checked and unchecked since the dialog opened.
    pub fn changes(&self) -> ReferenceChanges {
        let mut changes = ReferenceChanges::default();
        for (project, checked) in self.projects.iter().zip(&self.checked) {
            match (project.referenced, *checked) {
                (false, true) => changes.add_projects.push(project.file.clone()),
                (true, false) => changes.remove_projects.push(project.file.clone()),
                _ => {}
            }
        }
        changes.add_assemblies = self.assemblies.clone();
        changes
    }

    fn render_tab(&self, tab: ReferenceTab, label: &'static str, cx: &mut Context<Self>) -> Button {
        let selected = self.tab == tab;
        Button::new(label)
            .ghost()
            .small()
            .w_full()
            .justify_start()
            .label(label)
            .selected(selected)
            .on_click(cx.listener(move |this, _, _, cx| this.set_tab(tab, cx)))
    }

    fn render_projects(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let muted = cx.theme().muted_foreground;
        let warning = accents(cx).amber;
        self.projects
            .iter()
            .enumerate()
            .filter(|(_, project)| query.is_empty() || project.name.to_lowercase().contains(&query))
            .map(|(index, project)| {
                let file = project.file.clone();
                let blocked = project.blocked.clone();
                let label = SharedString::from(project.name.clone());
                h_flex()
                    .id(("referencia", index))
                    .w_full()
                    .px_2()
                    .py_1()
                    .gap_3()
                    .rounded_sm()
                    .hover(|row| row.bg(cx.theme().list_hover))
                    .child(
                        Checkbox::new(("projeto", index))
                            .label(label.clone())
                            .accessibility_label(format!("Referenciar {label}"))
                            .checked(self.checked[index])
                            .disabled(blocked.is_some())
                            .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                this.set_checked(&file, *checked, cx);
                            })),
                    )
                    .child(div().flex_1())
                    .child(match &blocked {
                        Some(reason) => h_flex()
                            .id(("bloqueado", index))
                            .gap_1()
                            .text_xs()
                            .text_color(warning)
                            .aria_label(reason.clone())
                            .test_support()
                            .child(Icon::new(AppIcon::Dismiss).xsmall())
                            .child(reason.clone())
                            .into_any_element(),
                        None => div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(project.shown_path.clone())
                            .into_any_element(),
                    })
                    .into_any_element()
            })
            .collect()
    }

    fn render_browse(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        if self.assemblies.is_empty() {
            let hint = "Escolha arquivos .dll com Procurar... para adicioná-los ao projeto.";
            return vec![div().p_2().text_sm().text_color(muted).child(hint).into_any_element()];
        }
        self.assemblies
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                h_flex()
                    .id(("assembly", index))
                    .px_2()
                    .py_1()
                    .gap_2()
                    .child(Icon::new(AppIcon::Library).small().text_color(accents(cx).olive))
                    .child(div().font_medium().child(name))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(path.display().to_string()),
                    )
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for ReferenceManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = match self.tab {
            ReferenceTab::Projects => self.render_projects(cx),
            ReferenceTab::Browse => self.render_browse(cx),
        };
        let browse = Button::new("procurar")
            .outline()
            .small()
            .label("Procurar...")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ReferenceManagerEvent::Browse)));
        h_flex()
            .items_start()
            .h(ui(320.))
            .gap_3()
            .child(
                v_flex()
                    .w(ui(130.))
                    .flex_none()
                    .gap_0p5()
                    .border_r_1()
                    .border_color(cx.theme().border)
                    .pr_2()
                    .child(self.render_tab(ReferenceTab::Projects, "Projetos", cx))
                    .child(self.render_tab(ReferenceTab::Browse, "Procurar", cx)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap_2()
                    .when(self.tab == ReferenceTab::Projects, |column| {
                        column.child(
                            Input::new(&self.search)
                                .small()
                                .prefix(Icon::new(AppIcon::Search).xsmall()),
                        )
                    })
                    .child(
                        v_flex()
                            .id("referencias")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .border_1()
                            .border_color(cx.theme().border)
                            .rounded_md()
                            .p_1()
                            .children(rows),
                    )
                    .when(self.tab == ReferenceTab::Browse, |column| {
                        column.child(h_flex().justify_end().child(browse))
                    }),
            )
    }
}

/// Opens the dialog over the window; `on_ok` gets the changes when the user confirms.
pub fn open(
    title: String,
    manager: Entity<ReferenceManager>,
    on_ok: impl Fn(ReferenceChanges, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    use gpui_kit::component::{WindowExt as _, dialog::DialogFooter};
    let on_ok = std::rc::Rc::new(on_ok);
    window.open_dialog(cx, move |dialog, _, cx| {
        let ok = {
            let (manager, on_ok) = (manager.clone(), on_ok.clone());
            Button::new("ok").primary().label("OK").on_click(move |_, window, cx| {
                let changes = manager.read(cx).changes();
                window.close_dialog(cx);
                on_ok(changes, window, cx);
            })
        };
        let cancel = Button::new("cancel")
            .outline()
            .label("Cancelar")
            .on_click(|_, window, cx| window.close_dialog(cx));
        dialog
            .w(crate::theme::ui_px(720., cx))
            .overlay_closable(false)
            .title(title.clone())
            .child(manager.clone())
            .footer(DialogFooter::new().child(h_flex().gap_2().child(ok).child(cancel)))
    });
}
