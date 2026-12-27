//! "Gerenciador de Pontos de Extremidade" (OLARIA-069): the HTTP endpoints of the web projects,
//! as Visual Studio's Endpoints Explorer, with "Gerar solicitação" into the `.http` file.

use std::{collections::HashSet, path::PathBuf};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, DockPlacement, Panel, PanelControl, PanelEvent},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use olaria_core::dotnet::endpoints::Endpoint;

use super::{EditorEvent, EditorView, panel_handle};
use crate::{assets::AppIcon, theme::ui};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndpointsEvent {
    Open(PathBuf, u32),
    /// "Gerar solicitação": the request goes to the project's `.http` file.
    Generate(Endpoint),
    Refresh,
}

#[derive(Debug, Clone)]
enum Row {
    Project(PathBuf, usize),
    Endpoint(usize),
}

pub struct EndpointsPanel {
    endpoints: Vec<Endpoint>,
    collapsed: HashSet<PathBuf>,
    selected: Option<usize>,
    rows: Vec<Row>,
    focus_handle: FocusHandle,
}

impl EventEmitter<EndpointsEvent> for EndpointsPanel {}
impl EventEmitter<PanelEvent> for EndpointsPanel {}

/// The color of a verb, as the Endpoints Explorer tells them apart.
fn verb_color(verb: &str, cx: &App) -> Hsla {
    match verb {
        "GET" => cx.theme().info,
        "POST" => cx.theme().success,
        "PUT" | "PATCH" => cx.theme().warning,
        _ => cx.theme().danger,
    }
}

impl EndpointsPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            endpoints: Vec::new(),
            collapsed: HashSet::new(),
            selected: None,
            rows: Vec::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn endpoints(&self) -> &[Endpoint] {
        &self.endpoints
    }

    pub fn set_endpoints(&mut self, endpoints: Vec<Endpoint>, cx: &mut Context<Self>) {
        self.endpoints = endpoints;
        self.selected = None;
        self.rebuild();
        cx.notify();
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::new();
        let mut project: Option<&PathBuf> = None;
        for (index, endpoint) in self.endpoints.iter().enumerate() {
            if project != Some(&endpoint.project) {
                project = Some(&endpoint.project);
                let count =
                    self.endpoints.iter().filter(|it| it.project == endpoint.project).count();
                rows.push(Row::Project(endpoint.project.clone(), count));
            }
            if !self.collapsed.contains(&endpoint.project) {
                rows.push(Row::Endpoint(index));
            }
        }
        self.rows = rows;
    }

    fn click(&mut self, index: usize, double: bool, cx: &mut Context<Self>) {
        match self.rows.get(index).cloned() {
            Some(Row::Project(project, _)) => {
                if !self.collapsed.remove(&project) {
                    self.collapsed.insert(project);
                }
                self.rebuild();
            }
            Some(Row::Endpoint(at)) => {
                self.selected = Some(at);
                if double && let Some(endpoint) = self.endpoints.get(at) {
                    let line = u32::try_from(endpoint.line).unwrap_or_default();
                    cx.emit(EndpointsEvent::Open(endpoint.file.clone(), line));
                }
            }
            None => {}
        }
        cx.notify();
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let row = self.rows[index].clone();
        let line = h_flex().w_full().h(ui(26.)).pr_1();
        match row {
            Row::Project(project, count) => {
                let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let arrow = match self.collapsed.contains(&project) {
                    true => IconName::ChevronRight,
                    false => IconName::ChevronDown,
                };
                line.child(
                    Button::new(("endpoint-project", index))
                        .ghost()
                        .w_full()
                        .h(ui(26.))
                        .px_2()
                        .rounded(px(0.))
                        .accessibility_label(name.clone())
                        .on_click(cx.listener(move |this, _, _, cx| this.click(index, false, cx)))
                        .child(
                            h_flex()
                                .w_full()
                                .gap_1p5()
                                .child(Icon::new(arrow).xsmall())
                                .child(
                                    Icon::new(AppIcon::Globe).small().text_color(cx.theme().info),
                                )
                                .child(div().flex_1().font_semibold().child(name))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(count.to_string()),
                                ),
                        ),
                )
                .into_any_element()
            }
            Row::Endpoint(at) => {
                let endpoint = self.endpoints[at].clone();
                let is_selected = self.selected == Some(at);
                let label = endpoint.label();
                let generate = endpoint.clone();
                line.when(is_selected, |line| line.bg(cx.theme().list_active))
                    .child(
                        Button::new(("endpoint", index))
                            .ghost()
                            .flex_1()
                            .min_w_0()
                            .h(ui(26.))
                            .px_2()
                            .rounded(px(0.))
                            .accessibility_label(label.clone())
                            .on_click(cx.listener(
                                move |this, event: &gpui_kit::ClickEvent, _, cx| {
                                    this.click(index, event.click_count() == 2, cx);
                                },
                            ))
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_2()
                                    .pl(ui(26.))
                                    .child(
                                        div()
                                            .w(ui(52.))
                                            .flex_none()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(verb_color(&endpoint.verb, cx))
                                            .child(endpoint.verb.clone()),
                                    )
                                    .child(
                                        div().flex_1().min_w_0().truncate().child(endpoint.route),
                                    ),
                            ),
                    )
                    .when(is_selected, |line| {
                        line.child(
                            Button::new(("generate", index))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(AppIcon::Send).text_color(cx.theme().info))
                                .tooltip("Gerar solicitação")
                                .accessibility_label(format!("Gerar solicitação {label}"))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(EndpointsEvent::Generate(generate.clone()));
                                })),
                        )
                    })
                    .into_any_element()
            }
        }
    }
}

impl BasePanel for EndpointsPanel {
    fn panel_name(&self) -> &'static str {
        "endpoints"
    }

    fn closable(&self, _: &App) -> bool {
        true
    }
}

impl Panel for EndpointsPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Pontos de Extremidade"
    }

    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Pontos de Extremidade".into())
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for EndpointsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for EndpointsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .bg(cx.theme().popover)
            .track_focus(&self.focus_handle)
            .child(
                h_flex()
                    .flex_none()
                    .p_1()
                    .gap_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Button::new("endpoints-refresh")
                            .ghost()
                            .xsmall()
                            .icon(AppIcon::Refresh)
                            .tooltip("Atualizar")
                            .accessibility_label("Atualizar pontos de extremidade")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(EndpointsEvent::Refresh))),
                    )
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(muted).child(format!(
                        "{} pontos de extremidade",
                        self.endpoints.len()
                    ))),
            )
            .map(|panel| match self.rows.is_empty() {
                true => panel.child(div().p_3().text_color(muted).child(
                    "Nenhum ponto de extremidade. A Olaria lê MapGet, MapPost... e os controladores dos projetos web.",
                )),
                false => panel.child(
                    uniform_list(
                        "endpoints",
                        self.rows.len(),
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            range.map(|index| this.render_row(index, cx)).collect::<Vec<_>>()
                        }),
                    )
                    .flex_1(),
                ),
            })
    }
}

impl EditorView {
    /// Shows the Endpoints Explorer beside the code, creating it the first time.
    pub fn show_endpoints(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Entity<EndpointsPanel> {
        let open = self.endpoints.as_ref().and_then(|(panel, _)| panel.upgrade());
        let panel = open.unwrap_or_else(|| {
            let panel = cx.new(EndpointsPanel::new);
            let subscription: Subscription =
                cx.subscribe(&panel, |_, _, event: &EndpointsEvent, cx| {
                    cx.emit(EditorEvent::Endpoints(event.clone()));
                });
            self.dock.update(cx, |dock, cx| {
                let handle = panel_handle(panel.clone());
                dock.add_panel_view(handle, DockPlacement::Right, None, window, cx);
            });
            self.endpoints = Some((panel.downgrade(), subscription));
            panel
        });
        self.show_panel(&panel, DockPlacement::Right, window, cx);
        panel
    }

    pub fn endpoints_panel(&self) -> Option<gpui_kit::Entity<EndpointsPanel>> {
        self.endpoints.as_ref()?.0.upgrade()
    }
}
