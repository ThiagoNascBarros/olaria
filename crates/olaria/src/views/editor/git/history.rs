//! "Histórico" panel, with the commits of the current branch.

use gpui_kit::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window,
    component::{
        ActiveTheme as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use jiff::tz::TimeZone;
use olaria_core::vcs::git::Commit;

use super::{DiffSource, GitEvent};
use crate::theme::{editor_background, ui};

/// "Histórico" panel, with the commits of the current branch.
pub struct HistoryPanel {
    commits: Vec<Commit>,
    selected: Option<String>,
    focus_handle: FocusHandle,
}

impl EventEmitter<GitEvent> for HistoryPanel {}
impl EventEmitter<PanelEvent> for HistoryPanel {}

impl HistoryPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { commits: Vec::new(), selected: None, focus_handle: cx.focus_handle() }
    }

    pub fn commits(&self) -> &[Commit] {
        &self.commits
    }

    pub fn set(&mut self, commits: Vec<Commit>, cx: &mut Context<Self>) {
        if commits != self.commits {
            self.commits = commits;
            cx.notify();
        }
    }

    fn render_commit(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let commit = self.commits[index].clone();
        let is_selected = self.selected.as_ref() == Some(&commit.hash);
        let muted = cx.theme().muted_foreground;
        let time = commit.time.to_zoned(TimeZone::system()).strftime("%d/%m/%Y %H:%M").to_string();
        let row = h_flex()
            .w_full()
            .gap_3()
            .child(
                div()
                    .flex_none()
                    .w(ui(64.))
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(cx.theme().primary)
                    .child(commit.short_hash().to_owned()),
            )
            .child(div().flex_1().min_w_0().truncate().child(commit.subject.clone()))
            .child(
                div()
                    .flex_none()
                    .w(ui(180.))
                    .truncate()
                    .text_color(muted)
                    .child(commit.author.clone()),
            )
            .child(div().flex_none().w(ui(130.)).text_color(muted).child(time));
        Button::new(("commit", index))
            .ghost()
            .w_full()
            .h(ui(26.))
            .px_3()
            .rounded(px(0.))
            .when(is_selected, |row| row.bg(cx.theme().list_active))
            .accessibility_label(format!("Commit: {}", commit.subject))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(commit.hash.clone());
                cx.emit(GitEvent::ShowDiff(DiffSource::Commit(commit.clone())));
                cx.notify();
            }))
            .child(row)
    }
}

impl BasePanel for HistoryPanel {
    fn panel_name(&self) -> &'static str {
        "history"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for HistoryPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Histórico"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for HistoryPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for HistoryPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = v_flex().size_full().bg(editor_background(cx)).track_focus(&self.focus_handle);
        if self.commits.is_empty() {
            return panel.child(
                div().p_3().text_color(cx.theme().muted_foreground).child("Nenhum commit ainda."),
            );
        }
        panel.child(
            uniform_list(
                "commits",
                self.commits.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range.map(|index| this.render_commit(index, cx)).collect::<Vec<_>>()
                }),
            )
            .flex_1(),
        )
    }
}
