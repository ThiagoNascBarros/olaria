//! "NuGet Packages" tab: search, install, update and remove.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Task, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _, Toggle},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::dotnet::{
    Dotnet,
    nuget::{self, InstalledPackage, PackageSummary},
    solution::Project,
};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Browse,
    Installed,
}

#[derive(Debug, Clone)]
pub enum PackagesEvent {
    Log(String),
    CloseRequested,
}

pub struct PackagesPanel {
    dotnet: Dotnet,
    projects: Vec<Project>,
    project: usize,
    tab: Tab,
    query: Entity<InputState>,
    found: Vec<PackageSummary>,
    installed: Vec<InstalledPackage>,
    message: Option<SharedString>,
    searching: Option<Task<()>>,
    listing: Option<Task<()>>,
    /// Package being installed or removed.
    changing: Option<(String, Task<()>)>,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<PackagesEvent> for PackagesPanel {}
impl EventEmitter<PanelEvent> for PackagesPanel {}

impl PackagesPanel {
    pub fn new(
        dotnet: Dotnet,
        projects: Vec<Project>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar pacotes"));
        let subscription = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                this.search(cx);
            }
        });
        let mut this = Self {
            dotnet,
            projects,
            project: 0,
            tab: Tab::Browse,
            query,
            found: Vec::new(),
            installed: Vec::new(),
            message: None,
            searching: None,
            listing: None,
            changing: None,
            focus_handle: cx.focus_handle(),
            _subscription: subscription,
        };
        this.list(cx);
        this
    }

    /// Chooses the project that receives the packages, as "Gerenciar pacotes NuGet" of a project
    /// does.
    pub fn select_project(&mut self, file: &Path, cx: &mut Context<Self>) {
        let Some(index) = self.projects.iter().position(|project| project.file == file) else {
            return;
        };
        if index != self.project {
            self.project = index;
            self.installed.clear();
            self.list(cx);
        }
        cx.notify();
    }

    pub fn show_installed(&mut self, cx: &mut Context<Self>) {
        self.tab = Tab::Installed;
        cx.notify();
    }

    /// The project that receives the packages.
    pub fn project(&self) -> Option<&Path> {
        self.projects.get(self.project).map(|project| project.file.as_path())
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value().trim().to_owned();
        let Some(folder) = self.projects.get(self.project).map(|p| p.dir().to_path_buf()) else {
            return;
        };
        self.tab = Tab::Browse;
        self.message = None;
        if text.is_empty() {
            self.searching = None;
            self.found.clear();
            return cx.notify();
        }
        let dotnet = self.dotnet.clone();
        // Replacing the task discards the previous search, including its wait.
        self.searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let search =
                cx.background_spawn(async move { nuget::search(&dotnet, &text, &folder) }).await;
            this.update(cx, |this, cx| {
                this.searching = None;
                match search {
                    Ok(found) => {
                        this.message = found.is_empty().then(|| "Nenhum pacote encontrado.".into());
                        this.found = found;
                    }
                    Err(error) => this.message = Some(error.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn list(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.projects.get(self.project) else { return };
        let (dotnet, file) = (self.dotnet.clone(), project.file.clone());
        self.listing = Some(cx.spawn(async move |this, cx| {
            let listed = cx.background_spawn(async move { nuget::installed(&dotnet, &file) }).await;
            this.update(cx, |this, cx| {
                this.listing = None;
                match listed {
                    Ok(installed) => this.installed = installed,
                    Err(error) => this.message = Some(error.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Installs `version` of the package, or removes it when it is `None`.
    fn change(&mut self, id: String, version: Option<String>, cx: &mut Context<Self>) {
        let Some(project) = self.projects.get(self.project) else { return };
        if self.changing.is_some() {
            return;
        }
        let file: PathBuf = project.file.clone();
        let folder = project.dir().to_path_buf();
        let mut arguments = match &version {
            Some(_) => vec!["add".into(), file.into_os_string(), "package".into()],
            None => vec!["remove".into(), file.into_os_string(), "package".into()],
        };
        arguments.push(id.clone().into());
        if let Some(version) = version {
            arguments.extend(["--version".into(), version.into()]);
        }
        let dotnet = self.dotnet.clone();
        let (sender, lines) = async_channel::unbounded();
        let running = cx.background_spawn(async move {
            dotnet.run(&arguments, &folder, &|line| {
                sender.try_send(line).ok();
            })
        });
        let task = cx.spawn(async move |this, cx| {
            while let Ok(line) = lines.recv().await {
                this.update(cx, |_, cx| cx.emit(PackagesEvent::Log(line))).ok();
            }
            let result = running.await;
            this.update(cx, |this, cx| {
                this.changing = None;
                this.message = result.err().map(|error| error.to_string().into());
                this.list(cx);
            })
            .ok();
        });
        self.changing = Some((id, task));
        self.message = None;
        cx.notify();
    }

    fn render_row(
        &self,
        index: usize,
        (id, version, details): (&str, &str, &str),
        actions: Vec<AnyElement>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        h_flex()
            .id(("package", index))
            .px_4()
            .py_2()
            .gap_3()
            .child(Icon::new(AppIcon::Cube).size(ui(22.)).text_color(cx.theme().primary))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex().gap_2().child(div().font_semibold().child(id.to_owned())).child(
                            div().text_color(cx.theme().muted_foreground).child(version.to_owned()),
                        ),
                    )
                    .when(!details.is_empty(), |text| {
                        text.child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(details.to_owned()),
                        )
                    }),
            )
            .children(actions)
    }

    fn render_button(
        &self,
        id: &str,
        label: &'static str,
        version: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.changing.as_ref().is_some_and(|(changing, _)| changing == id);
        let package = id.to_owned();
        Button::new(SharedString::from(format!("{label}:{id}")))
            .small()
            .outline()
            .label(label)
            .accessibility_label(format!("{label} {id}"))
            .loading(busy)
            .disabled(self.changing.is_some())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.change(package.clone(), version.clone(), cx);
            }))
            .into_any_element()
    }

    fn render_found(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let found = self.found.iter().enumerate();
        found
            .map(|(index, package)| {
                let installed = self.installed.iter().any(|installed| installed.id == package.id);
                let action = match installed {
                    true => div()
                        .text_xs()
                        .text_color(cx.theme().success)
                        .child("Instalado")
                        .into_any_element(),
                    false => self.render_button(
                        &package.id,
                        "Instalar",
                        Some(package.version.clone()),
                        cx,
                    ),
                };
                let summary = (&*package.id, &*package.version, &*package.description);
                self.render_row(index, summary, vec![action], cx).into_any_element()
            })
            .collect()
    }

    fn render_installed(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let installed = self.installed.iter().enumerate();
        installed
            .map(|(index, package)| {
                let mut actions = Vec::new();
                let mut details = String::new();
                if let Some(latest) = &package.latest {
                    details = format!("Versão {latest} disponível");
                    let action =
                        self.render_button(&package.id, "Atualizar", Some(latest.clone()), cx);
                    actions.push(action);
                }
                actions.push(self.render_button(&package.id, "Remover", None, cx));
                let summary = (&*package.id, &*package.version, &*details);
                self.render_row(index, summary, actions, cx).into_any_element()
            })
            .collect()
    }
}

impl PackagesPanel {
    /// Not in the middle of a change: reopening the tab would allow a second one to the project.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.changing.is_none() {
            cx.emit(PackagesEvent::CloseRequested);
        }
    }
}

impl BasePanel for PackagesPanel {
    fn panel_name(&self) -> &'static str {
        "packages"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for PackagesPanel {
    /// The name on the document tab bar, which draws its own tabs.
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Pacotes NuGet".into())
    }

    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex().gap_1p5().child("Pacotes NuGet").child(
            div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                Button::new("close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                    .accessibility_label("Fechar Pacotes NuGet")
                    // Reopening the tab would allow a second change to the same project.
                    .disabled(self.changing.is_some())
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.close(cx);
                    })),
            ),
        )
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for PackagesPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PackagesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = match self.tab {
            Tab::Browse => self.render_found(cx),
            Tab::Installed => self.render_installed(cx),
        };
        let busy = match self.tab {
            Tab::Browse => self.searching.is_some(),
            Tab::Installed => self.listing.is_some(),
        };
        let updates = self.installed.iter().filter(|package| package.latest.is_some()).count();
        let installed_label = match updates {
            0 => format!("Instalados ({})", self.installed.len()),
            _ => format!("Instalados ({}, {updates} com atualização)", self.installed.len()),
        };
        let names: Vec<SharedString> =
            self.projects.iter().map(|project| project.name.clone().into()).collect();
        let current = names.get(self.project).cloned().unwrap_or_else(|| "Sem projetos".into());
        let this = cx.entity();
        let selected = self.project;
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(
                h_flex()
                    .flex_none()
                    .p_3()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            Input::new(&self.query)
                                .id("package-query")
                                .aria_label("Pesquisar pacotes")
                                .prefix(Icon::new(IconName::Search).small()),
                        ),
                    )
                    .child(
                        Button::new("package-project")
                            .outline()
                            .label(current)
                            .accessibility_label("Projeto que recebe os pacotes")
                            .dropdown_caret(true)
                            .dropdown_menu(move |mut menu, _, _| {
                                for (index, name) in names.iter().enumerate() {
                                    let this = this.clone();
                                    let item = PopupMenuItem::new(name.clone())
                                        .checked(index == selected)
                                        .on_click(move |_, _, cx| {
                                            this.update(cx, |this, cx| {
                                                this.project = index;
                                                this.installed.clear();
                                                this.list(cx);
                                            });
                                        });
                                    menu = menu.item(item);
                                }
                                menu
                            }),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .px_3()
                    .pb_2()
                    .gap_2()
                    .child(
                        Toggle::new("browse")
                            .small()
                            .label("Procurar")
                            .checked(self.tab == Tab::Browse)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tab = Tab::Browse;
                                cx.notify();
                            })),
                    )
                    .child(
                        Toggle::new("installed")
                            .small()
                            .label(installed_label)
                            .checked(self.tab == Tab::Installed)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tab = Tab::Installed;
                                cx.notify();
                            })),
                    )
                    .when(busy, |bar| bar.child(Spinner::new().small())),
            )
            .children(self.message.clone().map(|message| {
                div().px_4().py_2().text_color(cx.theme().muted_foreground).child(message)
            }))
            .child(v_flex().flex_1().min_h_0().overflow_y_scrollbar().children(rows))
    }
}
