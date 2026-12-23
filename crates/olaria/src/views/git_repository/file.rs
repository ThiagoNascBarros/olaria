//! The history of one file, of a folder or of some lines (OLARIA-059), in the same list.

use std::{ops::Range, path::PathBuf};

use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
    },
    div,
};
use olaria_core::vcs::git::{Edge, GraphRow};

use super::{GitEvent, GitRepositoryPanel};
use crate::{assets::AppIcon, views::editor::DiffSource};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHistory {
    /// From the root of the repository.
    pub path: PathBuf,
    /// Counted from 1, as the last commit has them.
    pub lines: Option<Range<u32>>,
}

impl FileHistory {
    fn title(&self) -> String {
        let path = match self.path.as_os_str().is_empty() {
            true => "todo o repositório".to_owned(),
            false => self.path.display().to_string(),
        };
        match &self.lines {
            None => format!("Histórico de {path}"),
            Some(lines) if lines.end <= lines.start + 1 => {
                format!("Histórico da linha {} de {path}", lines.start)
            }
            Some(lines) => {
                format!("Histórico das linhas {} a {} de {path}", lines.start, lines.end - 1)
            }
        }
    }
}

/// The commits of a file are not next to each other in the repository: a single line ties them.
pub(super) fn single_line(count: usize, complete: bool) -> Vec<GraphRow> {
    let row = |index: usize| {
        let mut edges = Vec::new();
        if index > 0 {
            edges.push(Edge::In { column: 0, color: 0 });
        }
        if index + 1 < count || !complete {
            edges.push(Edge::Out { column: 0, color: 0 });
        }
        GraphRow { column: 0, color: 0, edges }
    };
    (0..count).map(row).collect()
}

impl GitRepositoryPanel {
    /// Shows only what changed this file; `None` goes back to the whole history.
    pub fn show_file(&mut self, history: Option<FileHistory>, cx: &mut Context<Self>) {
        self.history = history;
        self.selected = None;
        self.details = None;
        self.reading_details = None;
        self.change_view(cx);
    }

    pub fn file_history(&self) -> Option<&FileHistory> {
        self.history.as_ref()
    }

    /// "Comparar com Anterior": what the selected commit did to the file.
    fn file_diff(&self) -> Option<GitEvent> {
        let selected = self.selected.as_ref()?;
        let entry = self.entries.iter().find(|entry| entry.commit.hash == *selected)?;
        let path = &self.history.as_ref()?.path;
        let source = match &entry.file {
            // In a folder, the commit may have changed other files too.
            Some(file) if file.path == *path || !file.path.starts_with(path) => {
                DiffSource::CommitFile(entry.commit.clone(), file.clone())
            }
            _ => DiffSource::Commit(entry.commit.clone()),
        };
        Some(GitEvent::ShowDiff(source))
    }

    pub(super) fn compare_with_previous(&mut self, cx: &mut Context<Self>) {
        if let Some(event) = self.file_diff() {
            cx.emit(event);
        }
    }

    pub(super) fn render_file_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let title = self.history.as_ref()?.title();
        Some(
            h_flex()
                .flex_none()
                .px_3()
                .py_1()
                .gap_2()
                .bg(cx.theme().muted)
                .border_b_1()
                .border_color(cx.theme().border)
                .child(Icon::new(AppIcon::History).small())
                .child(
                    div()
                        .id("file-history")
                        .aria_label(title.clone())
                        .min_w_0()
                        .truncate()
                        .font_semibold()
                        .child(title)
                        .test_support(),
                )
                .child(
                    Button::new("compare-previous")
                        .outline()
                        .xsmall()
                        .icon(Icon::new(AppIcon::Compare))
                        .label("Comparar com Anterior")
                        .disabled(self.selected.is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.compare_with_previous(cx))),
                )
                .child(div().flex_1())
                .child(
                    Button::new("whole-history")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AppIcon::Dismiss))
                        .label("Mostrar todo o repositório")
                        .on_click(cx.listener(|this, _, _, cx| this.show_file(None, cx))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_say_what_the_history_is_of() {
        let title = |lines| FileHistory { path: "a/B.cs".into(), lines }.title();
        assert_eq!(title(None), "Histórico de a/B.cs");
        assert_eq!(title(Some(3..4)), "Histórico da linha 3 de a/B.cs");
        assert_eq!(title(Some(3..8)), "Histórico das linhas 3 a 7 de a/B.cs");
    }

    #[test]
    fn the_line_starts_at_the_first_and_ends_at_the_last() {
        let edges = |complete| -> Vec<_> {
            single_line(3, complete).iter().map(|row| row.edges.len()).collect()
        };
        assert_eq!(edges(true), [1, 2, 1]);
        assert_eq!(edges(false), [1, 2, 2]);
        assert!(single_line(1, true)[0].edges.is_empty());
    }
}
