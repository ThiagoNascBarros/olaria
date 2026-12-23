//! Start screen: recent projects and ways to get started.

use std::ffi::OsStr;
use std::path::PathBuf;

use gpui_kit::{
    App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FontWeight, Hsla, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    relative,
};
use jiff::{Zoned, tz::TimeZone};
use olaria_core::config::recent::{self, RecentEntry, RecentGroup};

use super::{clone::CloneView, display_path, logo};
use crate::{
    assets::AppIcon,
    theme::{accents, editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartEvent {
    Open(PathBuf),
    SetPinned(PathBuf, bool),
    Remove(PathBuf),
    NewProject,
    /// "Clonar um repositório".
    Clone,
    OpenProject,
    OpenFolder,
}

pub struct StartView {
    home: PathBuf,
    entries: Vec<RecentEntry>,
    query: Entity<InputState>,
    /// Takes the place of the lists while it is open.
    clone: Option<Entity<CloneView>>,
    _subscription: Subscription,
}

impl EventEmitter<StartEvent> for StartView {}

impl StartView {
    pub fn new(home: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar recentes"));
        let subscription = cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self { home, entries: Vec::new(), query, clone: None, _subscription: subscription }
    }

    pub fn set_entries(&mut self, entries: Vec<RecentEntry>, cx: &mut Context<Self>) {
        self.entries = entries;
        cx.notify();
    }

    pub fn set_clone(&mut self, clone: Option<Entity<CloneView>>, cx: &mut Context<Self>) {
        self.clone = clone;
        cx.notify();
    }

    fn matching(&self, cx: &App) -> Vec<RecentEntry> {
        let query = self.query.read(cx).value().trim().to_lowercase();
        let matches =
            |entry: &&RecentEntry| entry.path.to_string_lossy().to_lowercase().contains(&query);
        self.entries.iter().filter(matches).cloned().collect()
    }

    fn render_recents(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let now = Zoned::now();
        let entries = self.matching(cx);
        let message = match (self.entries.is_empty(), entries.is_empty()) {
            (true, _) => Some("Os projetos que você abrir aparecem aqui."),
            (false, true) => Some("Nenhum projeto recente corresponde à pesquisa."),
            _ => None,
        };
        let mut list = v_flex().size_full();
        for (group, members) in recent::group(&entries, &now) {
            list = list.child(
                div()
                    .px_3()
                    .pt_4()
                    .pb_1()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().muted_foreground)
                    .child(group.label()),
            );
            for entry in members {
                list = list.child(self.render_entry(entry, group, cx));
            }
        }
        list.when_some(message, |list, message| {
            list.child(div().p_3().text_color(cx.theme().muted_foreground).child(message))
        })
    }

    fn render_entry(
        &self,
        entry: &RecentEntry,
        group: RecentGroup,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let name = entry.path.file_name().unwrap_or(entry.path.as_os_str()).to_string_lossy();
        let name = SharedString::from(name.into_owned());
        let folder = entry.path.parent().unwrap_or(&entry.path);
        let folder = display_path(folder, &self.home);
        let (icon, color) = icon_for(entry, cx);
        let id = format!("recent:{}", entry.path.display());
        let (path, pinned) = (entry.path.clone(), entry.pinned);

        h_flex()
            .gap_1()
            .child(
                Button::new(id.clone())
                    .ghost()
                    .flex_1()
                    .min_w_0()
                    .h(ui(52.))
                    .px_3()
                    .accessibility_label(format!("Abrir {name} em {folder}"))
                    .on_click(emit(cx, StartEvent::Open(path.clone())))
                    .child(
                        h_flex()
                            .size_full()
                            .gap_3()
                            .child(Icon::new(icon).size(ui(22.)).text_color(color))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_start()
                                    .line_height(relative(1.35))
                                    .child(div().font_semibold().truncate().child(name.clone()))
                                    .child(
                                        div()
                                            .max_w_full()
                                            .truncate()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(folder),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(when(entry, group)),
                            ),
                    ),
            )
            .child(
                Button::new(format!("{id}:pin"))
                    .ghost()
                    .small()
                    .icon(
                        Icon::new(AppIcon::Pin)
                            .when(pinned, |icon| icon.text_color(cx.theme().primary)),
                    )
                    .tooltip(if pinned { "Desafixar" } else { "Fixar" })
                    .accessibility_label(format!(
                        "{} {name}",
                        if pinned { "Desafixar" } else { "Fixar" }
                    ))
                    .on_click(emit(cx, StartEvent::SetPinned(path.clone(), !pinned))),
            )
            .child(
                Button::new(format!("{id}:remove"))
                    .ghost()
                    .small()
                    .icon(Icon::new(AppIcon::Dismiss))
                    .tooltip("Remover da lista")
                    .accessibility_label(format!("Remover {name} da lista"))
                    .on_click(emit(cx, StartEvent::Remove(path))),
            )
    }

    /// The recent projects and what to start.
    fn render_home(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let heading = |text: &'static str| div().text_lg().font_semibold().child(text);
        h_flex()
            .items_start()
            .flex_wrap()
            .gap_12()
            .child(
                v_flex()
                    .flex_1()
                    .min_w(ui(400.))
                    .gap_2()
                    .child(div().px_3().child(heading("Abrir recente")))
                    .child(
                        div().px_3().child(
                            Input::new(&self.query)
                                .id("recent-query")
                                .aria_label("Pesquisar recentes")
                                .bg(editor_background(cx))
                                .cleanable(true)
                                .prefix(Icon::new(AppIcon::Search).small()),
                        ),
                    )
                    .child(self.render_recents(cx)),
            )
            .child(
                v_flex()
                    .w(ui(400.))
                    .gap_3()
                    .child(heading("Começar"))
                    .child(self.render_action(
                        "clone-repository",
                        AppIcon::CloudArrowDown,
                        "Clonar um repositório",
                        "Trazer o código de um servidor Git",
                        StartEvent::Clone,
                        cx,
                    ))
                    .child(self.render_action(
                        "new-project",
                        AppIcon::DocumentAdd,
                        "Criar um projeto",
                        "Começar um aplicativo de console em C#",
                        StartEvent::NewProject,
                        cx,
                    ))
                    .child(self.render_action(
                        "open-project",
                        AppIcon::FolderOpen,
                        "Abrir um projeto ou solução",
                        "Abrir um arquivo .sln, .slnx, .slnf ou .csproj",
                        StartEvent::OpenProject,
                        cx,
                    ))
                    .child(self.render_action(
                        "open-folder",
                        AppIcon::DocumentFolder,
                        "Abrir uma pasta local",
                        "Navegar e editar os arquivos de uma pasta",
                        StartEvent::OpenFolder,
                        cx,
                    )),
            )
    }

    fn render_action(
        &self,
        id: &'static str,
        icon: AppIcon,
        title: &'static str,
        description: &'static str,
        event: StartEvent,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        Button::new(id)
            .w_full()
            .h(ui(68.))
            .px_4()
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius_lg)
            .accessibility_label(title)
            .on_click(emit(cx, event))
            .child(
                h_flex()
                    .size_full()
                    .gap_4()
                    .child(Icon::new(icon).size(ui(26.)).text_color(cx.theme().primary))
                    .child(
                        v_flex()
                            .items_start()
                            .line_height(relative(1.4))
                            .child(div().font_semibold().child(title))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(description),
                            ),
                    ),
            )
    }
}

fn emit(
    cx: &Context<StartView>,
    event: StartEvent,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |_, _, _, cx| cx.emit(event.clone()))
}

fn icon_for(entry: &RecentEntry, cx: &App) -> (AppIcon, Hsla) {
    let colors = accents(cx);
    match entry.path.extension().and_then(OsStr::to_str) {
        Some("sln" | "slnx" | "slnf") => (AppIcon::Branches, colors.clay),
        Some("csproj") => (AppIcon::Project, colors.teal),
        _ => (AppIcon::Folder, colors.amber),
    }
}

fn when(entry: &RecentEntry, group: RecentGroup) -> String {
    let opened = entry.opened.to_zoned(TimeZone::system());
    let format = match group {
        RecentGroup::Today | RecentGroup::Yesterday => "%H:%M",
        _ => "%d/%m/%Y",
    };
    opened.strftime(format).to_string()
}

impl Render for StartView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().size_full().overflow_y_scrollbar().child(
            v_flex()
                .w_full()
                .max_w(ui(1120.))
                .mx_auto()
                .px_6()
                .py_10()
                .gap_10()
                .child(
                    h_flex().gap_5().child(logo(56., cx)).child(
                        v_flex()
                            .child(
                                div()
                                    .text_size(ui(34.))
                                    .line_height(relative(1.2))
                                    .font_semibold()
                                    .child("Olaria"),
                            )
                            .child(
                                div()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("C# e .NET no Linux"),
                            ),
                    ),
                )
                .child(match &self.clone {
                    Some(clone) => clone.clone().into_any_element(),
                    None => self.render_home(cx).into_any_element(),
                }),
        )
    }
}
