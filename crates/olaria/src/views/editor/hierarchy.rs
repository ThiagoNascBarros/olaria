//! The "Hierarquia" window (OLARIA-042): who calls a member and what it calls, or the base and
//! derived types of a type, with the places on the right. Each level is asked when it opens.

use std::{collections::HashMap, path::PathBuf};

use gpui_kit::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::{
    editing::search::LineMatch,
    language::{
        hierarchy::{Item, Link, Question, Row, Tree},
        navigation::Target,
    },
};

use crate::{
    assets::AppIcon,
    theme::{accents, editor_background, ui},
    views::go_to_all::symbol_icon,
};

/// The line of each place, by its file and start, to show it and to go to its column.
pub type SiteLines = HashMap<(PathBuf, (u32, u32)), LineMatch>;

/// Requests of the window that the workspace carries out.
#[derive(Debug, Clone, PartialEq)]
pub enum HierarchyEvent {
    /// What to ask the server, with the round to answer in.
    Ask(usize, Question),
    /// Ask again from the start, about what is at this place of the server's.
    Refresh { path: PathBuf, at: (u32, u32), types: bool },
    /// Show this line and column of this file.
    Open(PathBuf, (u32, u32)),
}

pub struct HierarchyPanel {
    root: PathBuf,
    tree: Tree,
    types: bool,
    lines: SiteLines,
    /// Changes with each new tree, so that late answers about the previous one are ignored.
    round: usize,
    selected: usize,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
}

impl EventEmitter<HierarchyEvent> for HierarchyPanel {}
impl EventEmitter<PanelEvent> for HierarchyPanel {}

impl HierarchyPanel {
    pub fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        Self {
            root,
            tree: Tree::default(),
            types: false,
            lines: SiteLines::new(),
            round: 0,
            selected: 0,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        }
    }

    /// Starts from a member, or from a type when `types`.
    pub fn show(&mut self, item: Item, types: bool, lines: SiteLines, cx: &mut Context<Self>) {
        self.tree = Tree::new(item, types);
        self.types = types;
        self.lines = lines;
        self.round += 1;
        self.selected = 0;
        if let Some(group) = self.tree.first_group() {
            self.toggle(group, cx);
        }
        cx.notify();
    }

    pub fn rows(&self) -> Vec<Row> {
        self.tree.rows()
    }

    pub fn answer(
        &mut self,
        round: usize,
        question: &Question,
        links: Vec<Link>,
        lines: SiteLines,
        cx: &mut Context<Self>,
    ) {
        if round == self.round {
            self.tree.answer(question, links);
            self.lines.extend(lines);
            cx.notify();
        }
    }

    pub fn failed(&mut self, round: usize, question: &Question, cx: &mut Context<Self>) {
        if round == self.round {
            self.tree.failed(question);
            cx.notify();
        }
    }

    pub fn toggle(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(question) = self.tree.toggle(id) {
            cx.emit(HierarchyEvent::Ask(self.round, question));
        }
        // What was selected may have been inside.
        if !self.tree.rows().iter().any(|row| row.id == self.selected) {
            self.selected = id;
        }
        cx.notify();
    }

    pub fn select(&mut self, id: usize, cx: &mut Context<Self>) {
        self.selected = id;
        if let Some(at) = self.tree.rows().iter().position(|row| row.id == id) {
            self.scroll.scroll_to_item(at);
        }
        cx.notify();
    }

    /// Goes to the first place of the selected row.
    pub fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(site) = self.tree.sites(self.selected).first().cloned() {
            self.open(&site, cx);
        }
    }

    fn line_of(&self, site: &Target) -> Option<&LineMatch> {
        self.lines.get(&(site.path.clone(), site.range.start))
    }

    fn open(&self, site: &Target, cx: &mut Context<Self>) {
        let (line, column) = site.range.start;
        let column = self.line_of(site).map_or(column, |found| found.column);
        cx.emit(HierarchyEvent::Open(site.path.clone(), (line, column)));
    }

    /// "Atualizar".
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.tree.root() else { return };
        cx.emit(HierarchyEvent::Refresh {
            path: item.target.path.clone(),
            at: item.target.range.start,
            types: self.types,
        });
    }

    /// "Limpar".
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.tree = Tree::default();
        self.lines.clear();
        self.round += 1;
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.tree.rows();
        let Some(at) = rows.iter().position(|row| row.id == self.selected) else { return };
        let row = &rows[at];
        match event.keystroke.key.as_str() {
            "up" => self.select(rows[at.saturating_sub(1)].id, cx),
            "down" => self.select(rows[(at + 1).min(rows.len() - 1)].id, cx),
            "right" if row.expandable && !row.expanded => self.toggle(row.id, cx),
            "right" => self.select(rows[(at + 1).min(rows.len() - 1)].id, cx),
            "left" if row.expanded => self.toggle(row.id, cx),
            "left" => {
                if let Some(parent) = self.tree.parent(row.id) {
                    self.select(parent, cx);
                }
            }
            "enter" => self.open_selected(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn render_toolbar(&self, empty: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tool = |id: &'static str, icon, label: &'static str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(label)
                .accessibility_label(format!("{label} hierarquia"))
                .disabled(empty)
        };
        h_flex()
            .flex_none()
            .px_2()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                tool("hierarchy-refresh", AppIcon::Refresh, "Atualizar")
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                tool("hierarchy-clear", AppIcon::Broom, "Limpar")
                    .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
            )
            .when(!empty, |bar| {
                bar.child(div().pl_1().text_color(cx.theme().muted_foreground).child(
                    match self.types {
                        true => "Hierarquia de Tipos",
                        false => "Hierarquia de Chamadas",
                    },
                ))
            })
    }

    fn render_row(&self, row: &Row, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (id, selected) = (row.id, row.id == self.selected);
        let chevron = match row.expanded {
            true => IconName::ChevronDown,
            false => IconName::ChevronRight,
        };
        let toggle = div().id(("hierarchy-toggle", id)).flex_none().size(ui(16.));
        let toggle = match row.expandable {
            true => toggle
                .aria_label(match row.expanded {
                    true => format!("Recolher {}", row.label),
                    false => format!("Expandir {}", row.label),
                })
                .child(Icon::new(chevron).size(ui(12.)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle(id, cx);
                }))
                .test_support()
                .into_any_element(),
            false => toggle.into_any_element(),
        };
        h_flex()
            .id(("hierarchy-row", id))
            .aria_label(format!("Hierarquia: {}", row.label))
            .flex_none()
            .w_full()
            .h(ui(24.))
            .pl(ui(8. + 16. * row.depth as f32))
            .pr_2()
            .gap_1()
            .when(selected, |line| line.bg(cx.theme().list_active))
            .child(toggle)
            .children(row.kind.map(|kind| {
                Icon::new(symbol_icon(kind)).small().text_color(accents(cx).teal).flex_none()
            }))
            .child(div().min_w_0().truncate().child(row.label.clone()))
            .when(row.loading, |line| {
                line.child(
                    div()
                        .flex_none()
                        .text_color(cx.theme().muted_foreground)
                        .child("procurando..."),
                )
            })
            .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                this.focus_handle.focus(window, cx);
                this.select(id, cx);
                if event.click_count() == 2 {
                    this.open_selected(cx);
                }
            }))
            .test_support()
    }

    fn render_site(
        &self,
        index: usize,
        site: &Target,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let file = site.path.strip_prefix(&self.root).unwrap_or(&site.path).display().to_string();
        let line = site.range.start.0 + 1;
        let text = self.line_of(site).map(|found| found.text.trim_end().to_owned());
        let text = text.unwrap_or_default();
        let site = site.clone();
        h_flex()
            .id(("hierarchy-site", index))
            .aria_label(format!("{file}, linha {line}: {text}"))
            .flex_none()
            .w_full()
            .h(ui(24.))
            .px_2()
            .gap_2()
            .hover(|row| row.bg(cx.theme().list_hover))
            .child(
                div()
                    .flex_none()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{file}:{line}")),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(text),
            )
            .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    this.open(&site, cx);
                }
            }))
            .test_support()
    }
}

impl BasePanel for HierarchyPanel {
    fn panel_name(&self) -> &'static str {
        "hierarchy"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for HierarchyPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Hierarquia".into())
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for HierarchyPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for HierarchyPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.tree.rows();
        let empty = rows.is_empty();
        let rows: Vec<_> = rows.iter().map(|row| self.render_row(row, cx)).collect();
        let sites = self.tree.sites(self.selected).to_vec();
        let sites: Vec<_> =
            sites.iter().enumerate().map(|(ix, site)| self.render_site(ix, site, cx)).collect();
        v_flex()
            .id("hierarchy-panel")
            .key_context("Hierarchy")
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key))
            .child(self.render_toolbar(empty, cx))
            .map(|panel| match empty {
                true => {
                    panel.child(div().p_3().text_color(cx.theme().muted_foreground).child(
                        "Use Exibir Hierarquia de Chamadas (Ctrl+K, Ctrl+T) sobre um membro.",
                    ))
                }
                false => panel.child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .items_start()
                        .child(
                            div()
                                .relative()
                                .w_3_5()
                                .h_full()
                                .child(
                                    v_flex()
                                        .id("hierarchy-rows")
                                        .size_full()
                                        .overflow_y_scroll()
                                        .track_scroll(&self.scroll)
                                        .children(rows),
                                )
                                .vertical_scrollbar(&self.scroll),
                        )
                        .child(
                            v_flex()
                                .id("hierarchy-sites")
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .border_l_1()
                                .border_color(cx.theme().border)
                                .overflow_y_scrollbar()
                                .children(sites),
                        ),
                ),
            })
    }
}
