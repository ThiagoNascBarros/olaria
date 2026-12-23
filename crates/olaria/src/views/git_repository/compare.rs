//! What changed between two commits, two branches, or a commit and the disk (OLARIA-062): the
//! files, in a tab. A click shows the differences of one.

use std::{ops::Range as Span, path::PathBuf};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, TestSupportExt as _,
    UniformListScrollHandle, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    uniform_list,
};
use olaria_core::vcs::git::{Change, Range, RangeFiles, Repository};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
    views::editor::{DiffSource, GitEvent, change_color},
};

pub struct ComparePanel {
    range: Range,
    found: Option<Result<RangeFiles, SharedString>>,
    selected: Option<PathBuf>,
    reading: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<GitEvent> for ComparePanel {}
impl EventEmitter<PanelEvent> for ComparePanel {}

fn counted(count: usize, one: &str, many: &str) -> String {
    if count == 1 { format!("1 {one}") } else { format!("{count} {many}") }
}

/// What is being compared and how much there is of it.
fn summary(range: &Range, found: &RangeFiles) -> String {
    let (from, to) = range.names();
    let files = counted(found.files.len(), "arquivo", "arquivos");
    match range.since_base {
        true => format!(
            "O que {to} traz para {from}: {files}. {} só em {to}, {} só em {from}.",
            counted(found.only_to, "commit", "commits"),
            counted(found.only_from, "commit", "commits"),
        ),
        false => format!("De {from} para {to}: {files}."),
    }
}

impl ComparePanel {
    pub fn new(repository: Repository, range: Range, cx: &mut Context<Self>) -> Self {
        let mut panel = Self {
            range: range.clone(),
            found: None,
            selected: None,
            reading: None,
            scroll: UniformListScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        };
        panel.show(repository, range, cx);
        panel
    }

    pub fn show(&mut self, repository: Repository, range: Range, cx: &mut Context<Self>) {
        (self.found, self.selected) = (None, None);
        self.range = range;
        self.read(repository, cx);
    }

    /// The files on disk change by themselves; two commits do not.
    pub fn refresh(&mut self, repository: Repository, cx: &mut Context<Self>) {
        if self.range.to.is_none() && self.reading.is_none() {
            self.read(repository, cx);
        }
    }

    fn read(&mut self, repository: Repository, cx: &mut Context<Self>) {
        let range = self.range.clone();
        let reading = cx.background_spawn(async move { repository.range_files(&range) });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let found = reading.await.map_err(|error| error.to_string().into());
            this.update(cx, |this, cx| {
                this.reading = None;
                if this.found.as_ref() != Some(&found) {
                    this.found = Some(found);
                    cx.notify();
                }
            })
            .ok();
        }));
        cx.notify();
    }

    pub fn files(&self) -> &[Change] {
        match &self.found {
            Some(Ok(found)) => &found.files,
            _ => &[],
        }
    }

    fn title_text(&self) -> String {
        let (from, to) = self.range.names();
        format!("Comparar {from} com {to}")
    }

    fn render_file(&self, index: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let change = self.files().get(index)?.clone();
        let name = change.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let folder = change.path.parent().map(|it| it.display().to_string()).unwrap_or_default();
        let is_selected = self.selected.as_ref() == Some(&change.path);
        let color = change_color(change.kind, cx);
        let row = h_flex()
            .id(("compared-file", index))
            .aria_label(format!("Arquivo comparado: {name}"))
            .w_full()
            .h(ui(24.))
            .px_3()
            .gap_2()
            .when(is_selected, |row| row.bg(cx.theme().list_active))
            .when(!is_selected, |row| row.hover(|it| it.bg(cx.theme().list_hover)))
            .child(
                div()
                    .flex_none()
                    .w(ui(12.))
                    .font_semibold()
                    .text_color(color)
                    .child(change.kind.letter()),
            )
            .child(div().flex_none().child(name))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(folder),
            );
        let row = row.on_click(cx.listener(move |this, _, _, cx| {
            this.selected = Some(change.path.clone());
            let source = DiffSource::Range(this.range.clone(), change.clone());
            cx.emit(GitEvent::ShowDiff(source));
            cx.notify();
        }));
        Some(row.test_support().into_any_element())
    }
}

impl BasePanel for ComparePanel {
    fn panel_name(&self) -> &'static str {
        "git-compare"
    }

    fn closable(&self, _: &App) -> bool {
        true
    }
}

impl Panel for ComparePanel {
    /// The name on the document tab bar, which draws its own tabs.
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.title_text().into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.title_text()
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for ComparePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ComparePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (summary, is_wrong) = match &self.found {
            None => ("Comparando...".to_owned(), false),
            Some(Err(problem)) => (problem.to_string(), true),
            Some(Ok(found)) => (summary(&self.range, found), false),
        };
        let count = self.files().len();
        let list = uniform_list(
            "compared-files",
            count,
            cx.processor(|this, span: Span<usize>, _, cx| {
                span.filter_map(|index| this.render_file(index, cx)).collect::<Vec<_>>()
            }),
        );
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(
                h_flex()
                    .flex_none()
                    .px_3()
                    .py_1p5()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(Icon::new(AppIcon::BranchCompare).small().flex_none())
                    .child(
                        div()
                            .id("compare-summary")
                            .aria_label(summary.clone())
                            .min_w_0()
                            .when(is_wrong, |it| it.text_color(cx.theme().danger))
                            .child(summary)
                            .test_support(),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list.track_scroll(&self.scroll).size_full())
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_says_who_has_what() {
        let mut range =
            Range { from: "main".into(), to: Some("feature/frete".into()), since_base: true };
        let found = RangeFiles { files: Vec::new(), only_from: 1, only_to: 3 };
        assert_eq!(
            summary(&range, &found),
            "O que feature/frete traz para main: 0 arquivos. 3 commits só em feature/frete, \
             1 commit só em main."
        );
        (range.from, range.to, range.since_base) = ("a1".repeat(20), None, false);
        assert_eq!(summary(&range, &found), "De a1a1a1a para arquivos locais: 0 arquivos.");
    }
}
