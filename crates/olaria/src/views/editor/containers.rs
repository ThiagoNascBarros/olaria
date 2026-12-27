//! "Contêineres" (OLARIA-070): the containers of this machine, as Visual Studio's Containers
//! window. On the left the list with Iniciar/Parar/Reiniciar/Remover; on the right the tabs
//! Ambiente, Rótulos, Portas, Volumes, Logs and Arquivos of the selected one.

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, DockPlacement, Panel, PanelControl, PanelEvent},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::docker::{Container, Details, FileEntry};

use super::{EditorEvent, EditorView, panel_handle};
use crate::{assets::AppIcon, theme::ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContainerTab {
    #[default]
    Environment,
    Labels,
    Ports,
    Volumes,
    Logs,
    Files,
}

impl ContainerTab {
    pub const ALL: [Self; 6] =
        [Self::Environment, Self::Labels, Self::Ports, Self::Volumes, Self::Logs, Self::Files];

    pub fn label(self) -> &'static str {
        match self {
            Self::Environment => "Ambiente",
            Self::Labels => "Rótulos",
            Self::Ports => "Portas",
            Self::Volumes => "Volumes",
            Self::Logs => "Logs",
            Self::Files => "Arquivos",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainersEvent {
    Refresh,
    /// The selected container, or the tab, changed: its data has to be read.
    Load(String, ContainerTab),
    /// `start`, `stop`, `restart` or `rm`.
    Act(&'static str, String),
    /// Lists a folder of the container in "Arquivos".
    Browse(String, String),
}

pub struct ContainersPanel {
    containers: Vec<Container>,
    selected: Option<String>,
    tab: ContainerTab,
    details: Option<Details>,
    logs: String,
    folder: String,
    files: Vec<FileEntry>,
    error: Option<SharedString>,
    focus_handle: FocusHandle,
}

impl EventEmitter<ContainersEvent> for ContainersPanel {}
impl EventEmitter<PanelEvent> for ContainersPanel {}

impl ContainersPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            containers: Vec::new(),
            selected: None,
            tab: ContainerTab::default(),
            details: None,
            logs: String::new(),
            folder: "/app".to_owned(),
            files: Vec::new(),
            error: None,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn containers(&self) -> &[Container] {
        &self.containers
    }

    pub fn selected(&self) -> Option<&Container> {
        let id = self.selected.as_ref()?;
        self.containers.iter().find(|it| &it.id == id)
    }

    pub fn tab(&self) -> ContainerTab {
        self.tab
    }

    pub fn details(&self) -> Option<&Details> {
        self.details.as_ref()
    }

    pub fn logs(&self) -> &str {
        &self.logs
    }

    pub fn files(&self) -> (&str, &[FileEntry]) {
        (&self.folder, &self.files)
    }

    /// The list read again. The selection stays if the container is still there; otherwise the
    /// first one is selected.
    pub fn set_containers(
        &mut self,
        containers: Result<Vec<Container>, String>,
        cx: &mut Context<Self>,
    ) {
        match containers {
            Ok(containers) => {
                self.containers = containers;
                self.error = None;
            }
            Err(error) => {
                self.containers.clear();
                self.error = Some(error.into());
            }
        }
        let still =
            self.selected.as_ref().is_some_and(|id| self.containers.iter().any(|it| &it.id == id));
        if !still {
            self.selected = self.containers.first().map(|it| it.id.clone());
            self.details = None;
        }
        if let Some(id) = self.selected.clone() {
            cx.emit(ContainersEvent::Load(id, self.tab));
        }
        cx.notify();
    }

    pub fn set_details(&mut self, id: &str, details: Details, cx: &mut Context<Self>) {
        if self.selected.as_deref() == Some(id) {
            self.details = Some(details);
            cx.notify();
        }
    }

    pub fn set_logs(&mut self, id: &str, logs: String, cx: &mut Context<Self>) {
        if self.selected.as_deref() == Some(id) {
            self.logs = logs;
            cx.notify();
        }
    }

    pub fn set_files(
        &mut self,
        id: &str,
        folder: String,
        files: Result<Vec<FileEntry>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.selected.as_deref() != Some(id) {
            return;
        }
        self.folder = folder;
        match files {
            Ok(files) => {
                self.files = files;
                self.error = None;
            }
            Err(error) => {
                self.files.clear();
                self.error = Some(error.into());
            }
        }
        cx.notify();
    }

    pub fn select(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected.as_ref() != Some(&id) {
            self.details = None;
            self.logs.clear();
            self.files.clear();
            self.folder = "/app".to_owned();
        }
        self.selected = Some(id.clone());
        cx.emit(ContainersEvent::Load(id, self.tab));
        cx.notify();
    }

    pub fn set_tab(&mut self, tab: ContainerTab, cx: &mut Context<Self>) {
        self.tab = tab;
        if let Some(id) = self.selected.clone() {
            match tab {
                ContainerTab::Files => cx.emit(ContainersEvent::Browse(id, self.folder.clone())),
                _ => cx.emit(ContainersEvent::Load(id, tab)),
            }
        }
        cx.notify();
    }

    fn act(&mut self, verb: &'static str, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.clone() {
            cx.emit(ContainersEvent::Act(verb, id));
        }
    }

    fn open_entry(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(id) = self.selected.clone() else { return };
        let folder = match name {
            ".." => match self.folder.trim_end_matches('/').rsplit_once('/') {
                Some(("", _)) | None => "/".to_owned(),
                Some((parent, _)) => parent.to_owned(),
            },
            _ => format!("{}/{name}", self.folder.trim_end_matches('/')),
        };
        cx.emit(ContainersEvent::Browse(id, folder));
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.selected().map(Container::is_running);
        let tool = |id: &'static str, icon: AppIcon, label: &'static str, enabled: bool| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(label)
                .accessibility_label(label)
                .disabled(!enabled)
        };
        h_flex()
            .flex_none()
            .p_1()
            .gap_0p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                tool("containers-refresh", AppIcon::Refresh, "Atualizar contêineres", true)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ContainersEvent::Refresh))),
            )
            .child(
                tool("container-start", AppIcon::Play, "Iniciar contêiner", running == Some(false))
                    .on_click(cx.listener(|this, _, _, cx| this.act("start", cx))),
            )
            .child(
                tool("container-stop", AppIcon::Stop, "Parar contêiner", running == Some(true))
                    .on_click(cx.listener(|this, _, _, cx| this.act("stop", cx))),
            )
            .child(
                tool(
                    "container-restart",
                    AppIcon::ArrowClockwise,
                    "Reiniciar contêiner",
                    running == Some(true),
                )
                .on_click(cx.listener(|this, _, _, cx| this.act("restart", cx))),
            )
            .child(
                tool("container-remove", AppIcon::Delete, "Remover contêiner", running.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.act("rm", cx))),
            )
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let mut list = v_flex().id("containers-list").flex_1().overflow_y_scroll();
        let mut group: Option<Option<String>> = None;
        for (index, container) in self.containers.iter().enumerate() {
            if group.as_ref() != Some(&container.compose) {
                group = Some(container.compose.clone());
                let title = match &container.compose {
                    Some(project) => format!("Compose: {project}"),
                    None => "Contêineres".to_owned(),
                };
                list = list.child(
                    div()
                        .px_2()
                        .pt_1p5()
                        .pb_0p5()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(title),
                );
            }
            let id = container.id.clone();
            let is_selected = self.selected.as_ref() == Some(&container.id);
            let color = match container.is_running() {
                true => cx.theme().success,
                false => muted,
            };
            list = list.child(
                Button::new(("container", index))
                    .ghost()
                    .w_full()
                    .h(ui(40.))
                    .px_2()
                    .rounded(px(0.))
                    .when(is_selected, |button| button.bg(cx.theme().list_active))
                    .accessibility_label(container.name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.select(id.clone(), cx)))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(Icon::new(AppIcon::Box).small().text_color(color))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_start()
                                    .child(div().truncate().child(container.name.clone()))
                                    .child(div().text_xs().truncate().text_color(muted).child(
                                        format!("{} · {}", container.image, container.status),
                                    )),
                            ),
                    ),
            );
        }
        list
    }

    fn table(headers: &[&'static str], rows: Vec<Vec<String>>, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let header = h_flex()
            .px_2()
            .h(ui(24.))
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(headers.iter().map(|title| {
                div().flex_1().text_xs().font_semibold().text_color(muted).child(*title)
            }));
        let lines = rows.into_iter().map(|cells| {
            h_flex().px_2().min_h(ui(24.)).gap_2().children(
                cells
                    .into_iter()
                    .map(|cell| div().flex_1().min_w_0().text_sm().truncate().child(cell)),
            )
        });
        v_flex().child(header).children(lines).into_any_element()
    }

    fn render_files(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut rows = v_flex().child(
            h_flex()
                .px_2()
                .h(ui(26.))
                .gap_1p5()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(Icon::new(AppIcon::FolderOpen).small().text_color(cx.theme().warning))
                .child(div().text_sm().child(self.folder.clone())),
        );
        let mut entries: Vec<(String, bool, String, String)> = Vec::new();
        if self.folder != "/" {
            entries.push(("..".into(), true, String::new(), String::new()));
        }
        entries.extend(self.files.iter().map(|it| {
            let size = if it.is_dir { String::new() } else { format!("{} B", it.size) };
            (it.name.clone(), it.is_dir, size, it.modified.clone())
        }));
        for (index, (name, is_dir, size, modified)) in entries.into_iter().enumerate() {
            let icon = if is_dir { AppIcon::Folder } else { AppIcon::Document };
            let open = name.clone();
            rows = rows.child(
                Button::new(("container-file", index))
                    .ghost()
                    .w_full()
                    .h(ui(24.))
                    .px_2()
                    .rounded(px(0.))
                    .accessibility_label(format!("Arquivo {name}"))
                    .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, _, cx| {
                        if is_dir && event.click_count() == 2 {
                            this.open_entry(&open, cx);
                        }
                    }))
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(Icon::new(icon).small().text_color(if is_dir {
                                cx.theme().warning
                            } else {
                                muted
                            }))
                            .child(div().flex_1().truncate().child(name))
                            .child(div().w(ui(90.)).text_xs().text_color(muted).child(size))
                            .child(div().w(ui(130.)).text_xs().text_color(muted).child(modified)),
                    ),
            );
        }
        rows.into_any_element()
    }

    fn render_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(details) = &self.details else {
            return div()
                .p_3()
                .text_color(cx.theme().muted_foreground)
                .child("Carregando...")
                .into_any_element();
        };
        let pairs = |pairs: &[(String, String)]| {
            pairs.iter().map(|(a, b)| vec![a.clone(), b.clone()]).collect()
        };
        match self.tab {
            ContainerTab::Environment => {
                Self::table(&["Nome", "Valor"], pairs(&details.environment), cx)
            }
            ContainerTab::Labels => Self::table(&["Nome", "Valor"], pairs(&details.labels), cx),
            ContainerTab::Volumes => {
                Self::table(&["Origem", "Destino"], pairs(&details.mounts), cx)
            }
            ContainerTab::Ports => {
                let rows = details.ports.iter().map(|port| {
                    let (number, kind) =
                        port.container.split_once('/').unwrap_or((&port.container, "tcp"));
                    vec![
                        port.host.clone().unwrap_or_else(|| "—".into()),
                        number.to_owned(),
                        kind.to_uppercase(),
                    ]
                });
                Self::table(&["Porta do host", "Porta do contêiner", "Tipo"], rows.collect(), cx)
            }
            ContainerTab::Logs => div()
                .p_2()
                .font_family(cx.theme().mono_font_family.clone())
                .text_sm()
                .children(self.logs.lines().map(|line| div().child(line.to_owned())))
                .into_any_element(),
            ContainerTab::Files => self.render_files(cx),
        }
    }
}

impl BasePanel for ContainersPanel {
    fn panel_name(&self) -> &'static str {
        "containers"
    }

    fn closable(&self, _: &App) -> bool {
        true
    }
}

impl Panel for ContainersPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Contêineres"
    }

    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Contêineres".into())
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for ContainersPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ContainersPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let left = v_flex()
            .w(ui(320.))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(self.render_toolbar(cx))
            .map(|left| match (&self.error, self.containers.is_empty()) {
                (Some(error), true) => {
                    left.child(div().p_3().text_color(cx.theme().danger).child(error.clone()))
                }
                (_, true) => left
                    .child(div().p_3().text_color(muted).child("Nenhum contêiner nesta máquina.")),
                _ => left.child(self.render_list(cx)),
            });
        let tabs = h_flex()
            .flex_none()
            .gap_1()
            .px_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(ContainerTab::ALL.into_iter().map(|tab| {
                let is_current = tab == self.tab;
                Button::new(SharedString::from(format!("container-tab-{}", tab.label())))
                    .ghost()
                    .small()
                    .label(tab.label())
                    .accessibility_label(format!("Guia {}", tab.label()))
                    .when(is_current, |button| button.border_b_2().border_color(cx.theme().primary))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_tab(tab, cx)))
            }));
        let right = v_flex().flex_1().min_w_0().h_full().when(self.selected.is_some(), |right| {
            right.child(tabs).child(
                div().id("container-tab").flex_1().overflow_y_scroll().child(self.render_tab(cx)),
            )
        });
        h_flex()
            .size_full()
            .bg(cx.theme().popover)
            .track_focus(&self.focus_handle)
            .child(left)
            .child(right)
    }
}

impl EditorView {
    /// Shows the "Contêineres" window under the code, creating it the first time.
    pub fn show_containers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Entity<ContainersPanel> {
        let open = self.containers.as_ref().and_then(|(panel, _)| panel.upgrade());
        let panel = open.unwrap_or_else(|| {
            let panel = cx.new(ContainersPanel::new);
            let subscription: Subscription =
                cx.subscribe(&panel, |_, _, event: &ContainersEvent, cx| {
                    cx.emit(EditorEvent::Containers(event.clone()));
                });
            self.dock.update(cx, |dock, cx| {
                dock.add_panel_view(
                    panel_handle(panel.clone()),
                    DockPlacement::Bottom,
                    None,
                    window,
                    cx,
                );
            });
            self.containers = Some((panel.downgrade(), subscription));
            panel
        });
        self.show_panel(&panel, DockPlacement::Bottom, window, cx);
        panel
    }

    pub fn containers_panel(&self) -> Option<gpui_kit::Entity<ContainersPanel>> {
        self.containers.as_ref()?.0.upgrade()
    }
}
