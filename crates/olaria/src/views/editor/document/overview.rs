//! The marks on the scrollbar of a tab (OLARIA-035): unsaved lines, lines Git sees as changed,
//! errors and warnings, breakpoints and the cursor, each in its own collection of the kit so one
//! can change without the others. The search marks are the quick bar's.

use std::{sync::Arc, time::Duration};

use gpui_kit::{
    AppContext as _, Context, Task,
    component::input::{
        OverviewRulerDecoration, OverviewRulerDecorationCollection, OverviewRulerLane, Rope,
        RopeExt as _,
    },
};
use lsp_types::{Diagnostic, DiagnosticSeverity};
use olaria_core::{
    editing::line_changes::{LineChange, changed_lines},
    vcs::git::Repository,
};

use super::DocumentPanel;
use crate::theme::editor_colors;

/// Typing waits this long before the changed lines are compared again.
const REFRESH_DELAY: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Error,
    Warning,
    Info,
}

/// Lines with marks, end exclusive for the changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OverviewLines {
    pub unsaved: Vec<(usize, usize)>,
    pub git: Vec<(usize, usize)>,
    pub diagnostics: Vec<usize>,
    pub breakpoints: Vec<usize>,
    pub bookmarks: Vec<usize>,
    pub cursor: Option<usize>,
}

pub(super) struct Overview {
    git: OverviewRulerDecorationCollection,
    unsaved: OverviewRulerDecorationCollection,
    marks: OverviewRulerDecorationCollection,
    breakpoints: OverviewRulerDecorationCollection,
    bookmarks: OverviewRulerDecorationCollection,
    cursor: OverviewRulerDecorationCollection,
    /// The file in the last commit, when Git tracks it.
    head: Option<Arc<str>>,
    /// First and last line of each diagnostic.
    diagnostics: Vec<(usize, usize, Level)>,
    breakpoint_lines: Vec<usize>,
    disabled_breakpoints: Vec<usize>,
    bookmark_lines: Vec<usize>,
    cursor_line: Option<usize>,
    /// Whether `cursor_line` is what the bar shows, so nothing is set again without a change.
    cursor_drawn: bool,
    unsaved_lines: Vec<(usize, usize)>,
    git_lines: Vec<(usize, usize)>,
    refresh: Task<()>,
    load_head: Task<()>,
}

impl Overview {
    pub(super) fn new(
        editor: &gpui_kit::Entity<gpui_kit::component::input::EditorState>,
        cx: &mut gpui_kit::App,
    ) -> Self {
        // Created in paint order: Git under the unsaved marks, the cursor on top.
        let [git, unsaved, marks, breakpoints, bookmarks, cursor] =
            editor.update(cx, |editor, cx| {
                std::array::from_fn(|_| {
                    editor.create_overview_ruler_decorations_collection(Vec::new(), cx)
                })
            });
        Self {
            git,
            unsaved,
            marks,
            breakpoints,
            bookmarks,
            cursor,
            head: None,
            diagnostics: Vec::new(),
            breakpoint_lines: Vec::new(),
            disabled_breakpoints: Vec::new(),
            bookmark_lines: Vec::new(),
            cursor_line: None,
            cursor_drawn: false,
            unsaved_lines: Vec::new(),
            git_lines: Vec::new(),
            refresh: Task::ready(()),
            load_head: Task::ready(()),
        }
    }
}

/// Bytes of whole lines `start..end`; an empty range marks the boundary before `start`.
pub(in crate::views::editor) fn line_bytes(
    text: &Rope,
    start: usize,
    end: usize,
) -> std::ops::Range<usize> {
    let lines = text.lines_len().max(1);
    let start = start.min(lines - 1);
    let from = text.line_start_offset(start);
    if end <= start {
        return from..from;
    }
    from..text.line_end_offset((end - 1).min(lines - 1)).max(from + 1).min(text.len().max(from))
}

fn mark(
    text: &Rope,
    change: &LineChange,
    lane: OverviewRulerLane,
    color: gpui_kit::Hsla,
) -> OverviewRulerDecoration {
    OverviewRulerDecoration::new(line_bytes(text, change.start, change.end))
        .with_lane(lane)
        .with_color(color)
}

impl DocumentPanel {
    /// Asks Git for the committed version of the file, outside the interface thread.
    pub(super) fn load_head(&mut self, cx: &mut Context<Self>) {
        let path = self.document.path().to_path_buf();
        self.overview.load_head = cx.spawn(async move |this, cx| {
            let head = cx.background_spawn(async move { read_head(&path) }).await;
            this.update(cx, |this, cx| {
                this.overview.head = head.map(Arc::from);
                this.schedule_overview(cx);
            })
            .ok();
        });
    }

    /// Compares the text with the saved one and with Git's after a pause.
    pub(super) fn schedule_overview(&mut self, cx: &mut Context<Self>) {
        let options = self.visual_options().scrollbar;
        if !options.show_changes {
            self.overview.refresh = Task::ready(());
            self.show_changes((Vec::new(), Vec::new()), cx);
            return;
        }
        let text = self.text(cx);
        let saved = self.saved.clone();
        let head = self.overview.head.clone();
        self.overview.refresh = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REFRESH_DELAY).await;
            let changes = cx
                .background_spawn(async move {
                    let unsaved = changed_lines(&saved, &text);
                    let git = head.map(|head| changed_lines(&head, &text)).unwrap_or_default();
                    (unsaved, git)
                })
                .await;
            this.update(cx, |this, cx| this.show_changes(changes, cx)).ok();
        });
    }

    fn show_changes(
        &mut self,
        (unsaved, git): (Vec<LineChange>, Vec<LineChange>),
        cx: &mut Context<Self>,
    ) {
        let colors = editor_colors(cx).overview;
        let text = self.editor.read(cx).text().clone();
        let lane = OverviewRulerLane::Left;
        let lines = |changes: &[LineChange]| {
            changes.iter().map(|change| (change.start, change.end)).collect()
        };
        self.overview.unsaved_lines = lines(&unsaved);
        self.overview.git_lines = lines(&git);
        let git = git.iter().map(|change| mark(&text, change, lane, colors.git)).collect();
        let unsaved =
            unsaved.iter().map(|change| mark(&text, change, lane, colors.unsaved)).collect();
        self.overview.git.set(git, cx);
        self.overview.unsaved.set(unsaved, cx);
    }

    /// Errors and warnings from the language server.
    pub(super) fn set_overview_diagnostics(
        &mut self,
        items: &[Diagnostic],
        cx: &mut Context<Self>,
    ) {
        self.overview.diagnostics = items
            .iter()
            .map(|item| {
                let level = match item.severity {
                    Some(DiagnosticSeverity::ERROR) => Level::Error,
                    Some(DiagnosticSeverity::WARNING) => Level::Warning,
                    _ => Level::Info,
                };
                (item.range.start.line as usize, item.range.end.line as usize, level)
            })
            .collect();
        self.show_marks(cx);
    }

    pub(super) fn show_marks(&mut self, cx: &mut Context<Self>) {
        let options = self.visual_options().scrollbar;
        let colors = editor_colors(cx).overview;
        let text = self.editor.read(cx).text().clone();
        let marks = match options.show_marks {
            true => self
                .overview
                .diagnostics
                .iter()
                .map(|&(start, end, level)| {
                    let color = match level {
                        Level::Error => colors.error,
                        Level::Warning => colors.warning,
                        Level::Info => colors.info,
                    };
                    OverviewRulerDecoration::new(line_bytes(&text, start, end + 1))
                        .with_lane(OverviewRulerLane::Right)
                        .with_color(color)
                })
                .collect(),
            false => Vec::new(),
        };
        self.overview.marks.set(marks, cx);
        let breakpoints = match options.show_breakpoints {
            true => self
                .overview
                .breakpoint_lines
                .iter()
                .map(|&line| {
                    OverviewRulerDecoration::new(line_bytes(&text, line, line + 1))
                        .with_lane(OverviewRulerLane::Left)
                        .with_color(colors.breakpoint)
                })
                .collect(),
            false => Vec::new(),
        };
        self.overview.breakpoints.set(breakpoints, cx);
        let bookmarks = match options.show_marks {
            true => self
                .overview
                .bookmark_lines
                .iter()
                .map(|&line| {
                    OverviewRulerDecoration::new(line_bytes(&text, line, line + 1))
                        .with_lane(OverviewRulerLane::Left)
                        .with_color(colors.bookmark)
                })
                .collect(),
            false => Vec::new(),
        };
        self.overview.bookmarks.set(bookmarks, cx);
        self.overview.cursor_drawn = false;
        self.update_cursor_mark(cx);
    }

    /// Lines with a breakpoint, starting at 0, as the debugger keeps them.
    pub fn set_breakpoint_lines(&mut self, mut lines: Vec<usize>, cx: &mut Context<Self>) {
        lines.sort_unstable();
        lines.dedup();
        if lines != self.overview.breakpoint_lines {
            self.overview.breakpoint_lines = lines;
            self.show_marks(cx);
        }
    }

    /// The ones among them that are turned off.
    pub fn set_disabled_breakpoints(&mut self, lines: Vec<usize>) {
        self.overview.disabled_breakpoints = lines;
    }

    /// Whether the breakpoint of the line is on. `None` without one.
    pub(in crate::views::editor) fn breakpoint_state(&self, line: usize) -> Option<bool> {
        let is_there = self.overview.breakpoint_lines.contains(&line);
        is_there.then(|| !self.overview.disabled_breakpoints.contains(&line))
    }

    /// Lines with an enabled bookmark, starting at 0.
    pub fn set_bookmark_lines(&mut self, mut lines: Vec<usize>, cx: &mut Context<Self>) {
        lines.sort_unstable();
        lines.dedup();
        if lines != self.overview.bookmark_lines {
            self.overview.bookmark_lines = lines;
            self.show_marks(cx);
        }
    }

    /// A thin line across the whole bar where the cursor is.
    pub(super) fn update_cursor_mark(&mut self, cx: &mut Context<Self>) {
        let show = self.visual_options().scrollbar.show_cursor;
        let line = self.editor.read(cx).cursor_position().line as usize;
        let wanted = show.then_some(line);
        if self.overview.cursor_drawn && self.overview.cursor_line == wanted {
            return;
        }
        self.overview.cursor_drawn = true;
        self.overview.cursor_line = wanted;
        let marks = match show {
            true => {
                let text = self.editor.read(cx).text().clone();
                let start = text.line_start_offset(line.min(text.lines_len().saturating_sub(1)));
                let color = editor_colors(cx).overview.cursor;
                vec![
                    OverviewRulerDecoration::new(start..start)
                        .with_lane(OverviewRulerLane::Full)
                        .with_color(color),
                ]
            }
            false => Vec::new(),
        };
        self.overview.cursor.set(marks, cx);
    }

    /// Options changed: draws every mark again.
    pub(in crate::views::editor) fn refresh_overview(&mut self, cx: &mut Context<Self>) {
        self.schedule_overview(cx);
        self.show_marks(cx);
    }

    /// What the bar shows, by lines starting at 0, for the tests and the status of the marks.
    pub fn overview_lines(&self) -> OverviewLines {
        let overview = &self.overview;
        OverviewLines {
            unsaved: overview.unsaved_lines.clone(),
            git: overview.git_lines.clone(),
            diagnostics: overview.diagnostics.iter().map(|&(start, _, _)| start).collect(),
            breakpoints: overview.breakpoint_lines.clone(),
            bookmarks: overview.bookmark_lines.clone(),
            cursor: overview.cursor_line,
        }
    }
}

fn read_head(path: &std::path::Path) -> Option<String> {
    let repository = Repository::find(path.parent()?).ok()??;
    // The editor keeps the text with this ending, whatever the file has.
    repository.head_text(path).ok()?.map(|text| text.replace("\r\n", "\n"))
}
