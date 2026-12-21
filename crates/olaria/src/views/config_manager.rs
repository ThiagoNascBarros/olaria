//! "Gerenciador de Configurações": the active solution configuration and platform, what each
//! project builds with, and `<Novo...>` / `<Editar...>` of configurations and platforms, as in
//! Visual Studio. Every change is written at once.

use std::path::{Path, PathBuf};

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
};
use olaria_core::dotnet::configs::{BuildConfig, ConfigList, ProjectConfig, SolutionConfigs};

use crate::theme::ui;

pub const NEW: &str = "<Novo...>";
pub const EDIT: &str = "<Editar...>";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigManagerEvent {
    /// The configurations changed: they are written to the solution.
    Changed(SolutionConfigs),
    /// The active solution configuration changed.
    Chosen(BuildConfig),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Editing {
    New { list: ConfigList, copy_from: Option<String>, for_projects: bool },
    Edit { list: ConfigList, renaming: Option<String> },
}

pub struct ConfigManager {
    configs: SolutionConfigs,
    active: BuildConfig,
    /// Project names, by `.csproj`.
    names: Vec<(PathBuf, String)>,
    editing: Option<Editing>,
    name: Entity<InputState>,
    error: Option<SharedString>,
}

impl EventEmitter<ConfigManagerEvent> for ConfigManager {}

fn list_label(list: ConfigList) -> &'static str {
    match list {
        ConfigList::Configuration => "configuração",
        ConfigList::Platform => "plataforma",
    }
}

impl ConfigManager {
    pub fn new(
        configs: SolutionConfigs,
        active: BuildConfig,
        names: Vec<(PathBuf, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Nome"));
        Self { configs, active, names, editing: None, name, error: None }
    }

    pub fn configs(&self) -> &SolutionConfigs {
        &self.configs
    }

    pub fn active(&self) -> &BuildConfig {
        &self.active
    }

    fn names(&self, list: ConfigList) -> &[String] {
        match list {
            ConfigList::Configuration => &self.configs.configurations,
            ConfigList::Platform => &self.configs.platforms,
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.emit(ConfigManagerEvent::Changed(self.configs.clone()));
        cx.notify();
    }

    /// Chooses the active configuration or platform of the solution.
    pub fn choose(&mut self, list: ConfigList, name: &str, cx: &mut Context<Self>) {
        match list {
            ConfigList::Configuration => self.active.configuration = name.to_owned(),
            ConfigList::Platform => self.active.platform = name.to_owned(),
        }
        cx.emit(ConfigManagerEvent::Chosen(self.active.clone()));
        cx.notify();
    }

    /// What `project` uses on the active solution configuration.
    pub fn set_project(&mut self, project: &Path, used: ProjectConfig, cx: &mut Context<Self>) {
        self.configs.set_project(&self.active.clone(), project, used);
        self.changed(cx);
    }

    /// `<Novo...>`: shows the name field, copying from the active one.
    pub fn start_new(&mut self, list: ConfigList, window: &mut Window, cx: &mut Context<Self>) {
        let copy_from = Some(match list {
            ConfigList::Configuration => self.active.configuration.clone(),
            ConfigList::Platform => self.active.platform.clone(),
        });
        self.editing = Some(Editing::New { list, copy_from, for_projects: false });
        self.name.update(cx, |name, cx| {
            name.set_value("", window, cx);
            name.focus(window, cx);
        });
        self.error = None;
        cx.notify();
    }

    pub fn start_edit(&mut self, list: ConfigList, cx: &mut Context<Self>) {
        self.editing = Some(Editing::Edit { list, renaming: None });
        self.error = None;
        cx.notify();
    }

    /// "Criar" of `<Novo...>` and "OK" of a rename.
    pub fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        let result = match self.editing.clone() {
            Some(Editing::New { list, copy_from, for_projects }) => {
                let added = self.configs.add(list, &name, copy_from.as_deref(), for_projects);
                if added.is_ok() {
                    self.choose(list, name.trim(), cx);
                }
                added
            }
            Some(Editing::Edit { list, renaming: Some(old) }) => {
                let renamed = self.configs.rename(list, &old, &name);
                let is_active = match list {
                    ConfigList::Configuration => self.active.configuration == old,
                    ConfigList::Platform => self.active.platform == old,
                };
                if renamed.is_ok() && is_active {
                    self.choose(list, name.trim(), cx);
                }
                renamed
            }
            _ => return,
        };
        match result {
            Ok(()) => {
                self.editing = match self.editing.take() {
                    Some(Editing::Edit { list, .. }) => {
                        Some(Editing::Edit { list, renaming: None })
                    }
                    _ => None,
                };
                self.changed(cx);
            }
            Err(error) => {
                self.error = Some(error.to_string().into());
                self.name.update(cx, |name, cx| name.focus(window, cx));
                cx.notify();
            }
        }
    }

    pub fn remove(&mut self, list: ConfigList, name: &str, cx: &mut Context<Self>) {
        match self.configs.remove(list, name) {
            Ok(()) => {
                if let Some(first) = self.names(list).first().cloned() {
                    let is_active = match list {
                        ConfigList::Configuration => self.active.configuration == name,
                        ConfigList::Platform => self.active.platform == name,
                    };
                    if is_active {
                        self.choose(list, &first, cx);
                    }
                }
                self.changed(cx);
            }
            Err(error) => {
                self.error = Some(error.to_string().into());
                cx.notify();
            }
        }
    }

    fn rename_start(
        &mut self,
        list: ConfigList,
        old: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name.update(cx, |name, cx| {
            name.set_value(old.clone(), window, cx);
            name.focus(window, cx);
        });
        self.editing = Some(Editing::Edit { list, renaming: Some(old) });
        cx.notify();
    }

    /// A list of the header: the names, then `<Novo...>` and `<Editar...>`.
    fn header_list(&self, list: ConfigList, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let (id, hint, label) = match list {
            ConfigList::Configuration => (
                "ativa-configuracao",
                "Configuração da solução ativa",
                self.active.configuration.clone(),
            ),
            ConfigList::Platform => {
                ("ativa-plataforma", "Plataforma da solução ativa", self.active.platform.clone())
            }
        };
        let names = self.names(list).to_vec();
        let current = label.clone();
        Button::new(id)
            .small()
            .outline()
            .label(label)
            .accessibility_label(hint)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for name in names.clone() {
                    let this = this.clone();
                    let checked = name == current;
                    menu = menu.item(PopupMenuItem::new(name.clone()).checked(checked).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| this.choose(list, &name, cx));
                        },
                    ));
                }
                let (new, edit) = (this.clone(), this.clone());
                menu.separator()
                    .item(PopupMenuItem::new(NEW).on_click(move |_, window, cx| {
                        new.update(cx, |this, cx| this.start_new(list, window, cx));
                    }))
                    .item(PopupMenuItem::new(EDIT).on_click(move |_, _, cx| {
                        edit.update(cx, |this, cx| this.start_edit(list, cx));
                    }))
            })
    }

    fn render_editing(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editing = self.editing.clone()?;
        let muted = cx.theme().muted_foreground;
        let cancel = Button::new("cancelar-edicao").small().ghost().label("Fechar").on_click(
            cx.listener(|this, _, _, cx| {
                this.editing = None;
                this.error = None;
                cx.notify();
            }),
        );
        let confirm = |label: &'static str| {
            Button::new("confirmar-nome")
                .small()
                .primary()
                .label(label)
                .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx)))
        };
        let field = Input::new(&self.name).id("config-name").aria_label("Nome").small().w(ui(180.));
        let body = match editing {
            Editing::New { list, copy_from, for_projects } => {
                let this = cx.entity();
                let mut sources: Vec<Option<String>> = vec![None];
                sources.extend(self.names(list).iter().cloned().map(Some));
                let source_label = copy_from.clone().unwrap_or_else(|| "<Vazio>".into());
                let copy = Button::new("copiar-de")
                    .small()
                    .outline()
                    .label(source_label)
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu, _, _| {
                        for source in sources.clone() {
                            let this = this.clone();
                            let label = source.clone().unwrap_or_else(|| "<Vazio>".into());
                            menu =
                                menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                                    let source = source.clone();
                                    this.update(cx, |this, cx| {
                                        if let Some(Editing::New { copy_from, .. }) =
                                            &mut this.editing
                                        {
                                            *copy_from = source;
                                        }
                                        cx.notify();
                                    });
                                }));
                        }
                        menu
                    });
                let for_label = "Criar novas configurações de projeto";
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .font_semibold()
                            .child(format!("Nova {} da solução", list_label(list))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(field)
                            .child(div().text_color(muted).child("Copiar de:"))
                            .child(copy),
                    )
                    .child(
                        Checkbox::new("para-projetos")
                            .label(for_label)
                            .checked(for_projects)
                            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                if let Some(Editing::New { for_projects, .. }) = &mut this.editing {
                                    *for_projects = *checked;
                                }
                                cx.notify();
                            })),
                    )
                    .child(h_flex().gap_2().justify_end().child(cancel).child(confirm("Criar")))
                    .into_any_element()
            }
            Editing::Edit { list, renaming } => {
                let rows = self.names(list).iter().cloned().enumerate().map(|(index, name)| {
                    let row = h_flex().gap_2().py_0p5().id(("nome", index));
                    if renaming.as_deref() == Some(name.as_str()) {
                        return row
                            .child(
                                Input::new(&self.name)
                                    .id("config-name")
                                    .aria_label("Nome")
                                    .small()
                                    .w(ui(180.)),
                            )
                            .child(confirm("OK"))
                            .into_any_element();
                    }
                    let (rename, remove) = (name.clone(), name.clone());
                    row.child(div().w(ui(180.)).child(name.clone()))
                        .child(
                            Button::new(("renomear", index))
                                .xsmall()
                                .ghost()
                                .label("Renomear")
                                .accessibility_label(format!("Renomear {name}"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.rename_start(list, rename.clone(), window, cx);
                                })),
                        )
                        .child(
                            Button::new(("remover", index))
                                .xsmall()
                                .ghost()
                                .label("Remover")
                                .accessibility_label(format!("Remover {name}"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove(list, &remove, cx);
                                })),
                        )
                        .into_any_element()
                });
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .font_semibold()
                            .child(format!("Editar {}s da solução", list_label(list))),
                    )
                    .children(rows)
                    .child(h_flex().justify_end().child(cancel))
                    .into_any_element()
            }
        };
        Some(
            v_flex()
                .p_3()
                .gap_2()
                .border_1()
                .border_color(cx.theme().border)
                .rounded_md()
                .bg(cx.theme().muted.opacity(0.4))
                .child(body)
                .children(self.error.clone().map(|error| {
                    div()
                        .id("erro-configuracao")
                        .aria_label(error.clone())
                        .test_support()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(error)
                }))
                .into_any_element(),
        )
    }

    fn render_row(
        &self,
        index: usize,
        project: &Path,
        name: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let used = self.configs.project(&self.active, project);
        let this = cx.entity();
        let pick = |id: &'static str, current: String, names: Vec<String>, platform: bool| {
            let this = this.clone();
            let (project, used) = (project.to_path_buf(), used.clone());
            Button::new((id, index))
                .xsmall()
                .ghost()
                .w_full()
                .justify_between()
                .label(current.clone())
                .accessibility_label(format!(
                    "{} de {name}",
                    if platform { "Plataforma" } else { "Configuração" }
                ))
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for value in names.clone() {
                        let this = this.clone();
                        let (project, used) = (project.clone(), used.clone());
                        let checked = value == current;
                        menu =
                            menu.item(PopupMenuItem::new(value.clone()).checked(checked).on_click(
                                move |_, _, cx| {
                                    let mut used = used.clone();
                                    match platform {
                                        true => used.config.platform = value.clone(),
                                        false => used.config.configuration = value.clone(),
                                    }
                                    this.update(cx, |this, cx| {
                                        this.set_project(&project, used, cx)
                                    });
                                },
                            ));
                    }
                    menu
                })
        };
        let mut platforms = self.configs.platforms.clone();
        if !platforms.iter().any(|p| olaria_core::dotnet::configs::same_platform(p, "Any CPU")) {
            platforms.insert(0, "Any CPU".into());
        }
        let build = {
            let (project, used) = (project.to_path_buf(), used.clone());
            Checkbox::new(("compilar", index))
                .checked(used.build)
                .accessibility_label(format!("Compilar {name}"))
                .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                    let used = ProjectConfig { build: *checked, ..used.clone() };
                    this.set_project(&project, used, cx);
                }))
        };
        h_flex()
            .id(("projeto", index))
            .px_2()
            .py_0p5()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().truncate().child(name.to_owned()))
            .child(div().w(ui(150.)).child(pick(
                "cfg-projeto",
                used.config.configuration.clone(),
                self.configs.configurations.clone(),
                false,
            )))
            .child(div().w(ui(150.)).child(pick(
                "plat-projeto",
                used.config.platform.clone(),
                platforms,
                true,
            )))
            .child(div().w(ui(70.)).flex().justify_center().child(build))
            .into_any_element()
    }
}

impl Render for ConfigManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let names = self.names.clone();
        let rows: Vec<AnyElement> = names
            .iter()
            .enumerate()
            .map(|(index, (project, name))| self.render_row(index, project, name, cx))
            .collect();
        let header =
            |text: &'static str| div().text_xs().font_semibold().text_color(muted).child(text);
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(div().child("Configuração da solução ativa:"))
                    .child(self.header_list(ConfigList::Configuration, cx))
                    .child(div().ml_4().child("Plataforma da solução ativa:"))
                    .child(self.header_list(ConfigList::Platform, cx)),
            )
            .children(self.render_editing(cx))
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child("Contextos de projeto (marque os projetos a compilar):"),
            )
            .child(
                v_flex()
                    .id("contextos")
                    .max_h(ui(320.))
                    .overflow_y_scroll()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_md()
                    .child(
                        h_flex()
                            .px_2()
                            .py_1()
                            .gap_2()
                            .bg(cx.theme().muted.opacity(0.5))
                            .child(div().flex_1().child(header("Projeto")))
                            .child(div().w(ui(150.)).child(header("Configuração")))
                            .child(div().w(ui(150.)).child(header("Plataforma")))
                            .child(
                                div().w(ui(70.)).flex().justify_center().child(header("Compilar")),
                            ),
                    )
                    .children(rows),
            )
    }
}

/// Opens the dialog; it has only "Fechar", since every change is already written.
pub fn open(manager: Entity<ConfigManager>, window: &mut Window, cx: &mut gpui_kit::App) {
    use gpui_kit::component::{WindowExt as _, dialog::DialogFooter};
    window.open_dialog(cx, move |dialog, _, cx| {
        let close = Button::new("fechar")
            .outline()
            .label("Fechar")
            .on_click(|_, window, cx| window.close_dialog(cx));
        dialog
            .w(crate::theme::ui_px(760., cx))
            .overlay_closable(false)
            .title("Gerenciador de Configurações")
            .child(manager.clone())
            .footer(DialogFooter::new().child(close))
    });
}
