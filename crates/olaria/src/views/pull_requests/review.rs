//! The differences of a file of a pull request, with what was said about each line.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    Div, ElementId, WeakEntity,
    component::{
        diff::{
            Diff, DiffAnnotation, DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
            DiffState,
        },
        input::{Textarea, TextareaState},
    },
};
use olaria_core::hosting::github::{LinePlace, PullDetails, Side, Thread};

use super::{
    pull::{OpenPull, Shown},
    *,
};
use crate::theme::ui;

/// What a text being written is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    Answer(u64),
    Line(LinePlace),
}

#[derive(Clone)]
pub(super) struct Writing {
    pub target: Target,
    pub field: Entity<TextareaState>,
}

pub(super) fn empty_diff(cx: &mut App) -> Entity<DiffState> {
    cx.new(|cx| DiffState::new([], cx).with_mode(DiffMode::Split).with_context_lines(None))
}

fn diff_side(side: Side) -> DiffSide {
    match side {
        Side::Left => DiffSide::Original,
        Side::Right => DiffSide::Modified,
    }
}

fn position(path: &SharedString, place: &LinePlace) -> DiffLinePosition {
    DiffLinePosition::new(path.clone(), diff_side(place.side), place.line)
}

/// What draws a conversation, also from inside the differences, where the tab is out of reach.
#[derive(Clone)]
pub(super) struct ThreadView {
    this: WeakEntity<PullsPanel>,
    writing: Option<Writing>,
    is_working: bool,
}

impl ThreadView {
    pub fn new(panel: &PullsPanel, open: &OpenPull, cx: &mut Context<PullsPanel>) -> Self {
        Self {
            this: cx.weak_entity(),
            writing: open.writing.clone(),
            is_working: panel.is_working(),
        }
    }

    fn act(
        &self,
        action: impl Fn(&mut PullsPanel, &mut Window, &mut Context<PullsPanel>) + 'static,
    ) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
        let this = self.this.clone();
        move |_, window, cx| {
            this.update(cx, |this, cx| action(this, window, cx)).ok();
        }
    }

    pub fn render(&self, thread: &Thread, cx: &App) -> Div {
        let id = thread.id;
        let comments = thread.comments.iter().enumerate().map(|(index, comment)| {
            let title = format!("{} em {}", comment.author, time_text(comment.time));
            let label = format!("{}: {}", comment.author, comment.body);
            let name = ElementId::from(SharedString::from(format!("comment-{id}-{index}")));
            said(("comment-text", id as usize * 1000 + index), title, comment.body.clone(), cx)
                .id(name)
                .aria_label(label)
                .test_support()
        });
        let block = v_flex().gap_2().children(comments);
        match &self.writing {
            Some(writing) if writing.target == Target::Answer(id) => {
                block.child(self.render_field(writing))
            }
            _ => block.child(h_flex().child(
                Button::new(("answer", id as usize)).ghost().xsmall().label("Responder").on_click(
                    self.act(move |this, window, cx| {
                        this.write(Target::Answer(id), window, cx);
                    }),
                ),
            )),
        }
    }

    fn render_field(&self, writing: &Writing) -> Div {
        let (name, send) = match writing.target {
            Target::Answer(_) => ("Resposta", "Enviar resposta"),
            Target::Line(_) => ("Comentário na linha", "Comentar na linha"),
        };
        let field = Textarea::new(&writing.field).aria_label(name);
        let buttons = h_flex()
            .gap_2()
            .child(
                Button::new("send-line-comment")
                    .primary()
                    .xsmall()
                    .label(send)
                    .disabled(self.is_working)
                    .on_click(self.act(PullsPanel::send_writing)),
            )
            .child(Button::new("cancel-line-comment").ghost().xsmall().label("Cancelar").on_click(
                self.act(|this, _, cx| {
                    if let Some(open) = &mut this.open {
                        open.writing = None;
                        cx.notify();
                    }
                }),
            ));
        v_flex().gap_2().child(field).child(buttons)
    }
}

impl PullsPanel {
    /// Shows the differences of a file.
    pub fn show_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        let Some(details) = &open.details else { return };
        let file = details.files.iter().find(|it| it.path == path);
        let patch = file.and_then(|it| it.patch.as_deref()).unwrap_or_default();
        let files = DiffFile::parse(patch).unwrap_or_default();
        open.diff.update(cx, |diff, cx| diff.set_files(files, cx));
        // A text on a line of another file would be left out of sight.
        if open.shown != Shown::File(path.clone())
            && matches!(&open.writing, Some(Writing { target: Target::Line(_), .. }))
        {
            open.writing = None;
        }
        open.shown = Shown::File(path);
        cx.notify();
    }

    /// Opens the field to comment a line of the file that shows.
    pub fn write_on_line(&mut self, place: LinePlace, window: &mut Window, cx: &mut Context<Self>) {
        self.write(Target::Line(place), window, cx);
    }

    fn write(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        if open.writing.as_ref().is_some_and(|it| it.target == target) {
            return;
        }
        let field = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(2, 8).placeholder("Escreva em Markdown")
        });
        let focus = field.focus_handle(cx);
        open.writing = Some(Writing { target, field });
        focus.focus(window, cx);
        cx.notify();
    }

    fn send_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(writing) = self.open.as_ref().and_then(|it| it.writing.clone()) else { return };
        let text = writing.field.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let (target, sent) = (writing.target.clone(), writing.target);
        self.change_pull(
            window,
            cx,
            move |github, slug, pull| match &target {
                Target::Answer(thread) => github.answer(slug, pull.number, *thread, &text),
                Target::Line(place) => github.comment_line(slug, pull, place, &text),
            },
            move |open, _, _| {
                if open.writing.as_ref().is_some_and(|it| it.target == sent) {
                    open.writing = None;
                }
            },
        );
    }

    pub(super) fn render_review(
        &self,
        open: &OpenPull,
        details: &PullDetails,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let shown = open.diff.read(cx).files().first().map(|file| file.path().clone());
        let has_patch = details.files.iter().any(|it| it.path == path && it.patch.is_some());
        let (Some(shown), true) = (shown, has_patch) else {
            let text = "O GitHub não mostra as diferenças deste arquivo.";
            return div().p_3().text_color(muted).child(text).into_any_element();
        };
        let threads = details.threads.iter().filter(|it| it.path == path);
        let threads: Rc<Vec<Thread>> = Rc::new(threads.cloned().collect());
        let mut annotations: Vec<_> = threads
            .iter()
            .enumerate()
            .filter_map(|(index, thread)| {
                let place = position(&shown, thread.place.as_ref()?);
                Some(DiffAnnotation::line(("thread", index), place))
            })
            .collect();
        if let Some(Writing { target: Target::Line(place), .. }) = &open.writing {
            annotations.push(DiffAnnotation::line("new-comment", position(&shown, place)));
        }
        let view = ThreadView::new(self, open, cx);
        let (this, file) = (cx.weak_entity(), path.to_path_buf());
        let diff = Diff::new(&open.diff)
            .annotations(annotations)
            .render_annotation(move |annotation, _, cx| {
                let block = match annotation.id() {
                    ElementId::NamedInteger(_, index) => {
                        threads.get(*index as usize).map(|thread| view.render(thread, cx))
                    }
                    _ => view.writing.as_ref().map(|writing| view.render_field(writing)),
                };
                block
                    .unwrap_or_else(div)
                    .w_full()
                    .max_w(ui(640.))
                    .font_family(cx.theme().font_family.clone())
            })
            .on_add_annotation(move |range: &DiffLineRange, window, cx| {
                let side = match range.end_side() {
                    DiffSide::Original => Side::Left,
                    DiffSide::Modified => Side::Right,
                };
                let place = LinePlace { path: file.clone(), side, line: range.end() };
                this.update(cx, |this, cx| this.write_on_line(place, window, cx)).ok();
            });
        diff.size_full().into_any_element()
    }
}
