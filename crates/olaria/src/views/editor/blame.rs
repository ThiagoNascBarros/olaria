//! Who changed each line (OLARIA-059): "Blame (Anotar)", a column to the left of the code, and the
//! text after the line of the cursor.

use std::{cell::Cell, collections::HashMap, rc::Rc, time::Duration};

use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, ClipboardItem, Context, Hsla,
    InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels, Point, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, TestSupportExt as _, Window, canvas,
    component::{
        ActiveTheme as _, h_flex,
        input::RopeExt as _,
        menu::{ContextMenuExt as _, PopupMenuItem},
        tooltip::Tooltip,
    },
    div, px,
};
use jiff::{Timestamp, tz::TimeZone};
use olaria_core::{
    language::lens::ago,
    vcs::git::{Blame, Commit, Repository, Revision},
};

use super::{DocumentEvent, DocumentPanel};
use crate::theme::{accents, code_size, editor_background, is_dark, ui, ui_px};

/// Pause before the text after the line shows, so that it does not blink while the cursor moves.
const INLINE_DELAY: Duration = Duration::from_millis(500);
/// Pause after typing before asking Git again. Until then the lines move with the text.
const BLAME_DELAY: Duration = Duration::from_millis(900);
/// Size of the column's text, compared to the code.
const FONT_SCALE: f32 = 0.85;
const WIDTH: f32 = 270.;

pub(super) struct BlameState {
    /// "Blame (Anotar)" is on.
    column: bool,
    /// "Mostrar blame na linha atual" is on.
    inline: bool,
    known: Option<Rc<Blame>>,
    /// The whole message of each commit.
    messages: Rc<HashMap<String, SharedString>>,
    /// The tab shows the file as a commit left it.
    revision: Option<(Repository, Revision)>,
    /// The line whose text shows after it, starting at 0.
    inline_line: Option<u32>,
    cursor_line: Option<u32>,
    /// The top left corner of the column when last drawn.
    corner: Rc<Cell<Option<Point<Pixels>>>>,
    asking: Task<()>,
    waiting: Task<()>,
}

impl BlameState {
    pub(super) fn new() -> Self {
        Self {
            column: false,
            inline: false,
            known: None,
            messages: Rc::default(),
            revision: None,
            inline_line: None,
            cursor_line: None,
            corner: Rc::default(),
            asking: Task::ready(()),
            waiting: Task::ready(()),
        }
    }
}

fn date(commit: &Commit) -> String {
    commit.time.to_zoned(TimeZone::system()).strftime("%d/%m/%Y").to_string()
}

/// The newest is the strongest.
fn age_color(age: usize, cx: &App) -> Hsla {
    let strongest = if is_dark(cx) { 0.4 } else { 0.45 };
    editor_background(cx).blend(accents(cx).clay.opacity(0.05 + strongest * age as f32 / 9.))
}

impl DocumentPanel {
    /// "Blame (Anotar)".
    pub fn toggle_blame(&mut self, cx: &mut Context<Self>) {
        self.blame.column = !self.blame.column;
        self.refresh_blame(Duration::ZERO, cx);
        cx.notify();
    }

    pub fn shows_blame(&self) -> bool {
        self.blame.column
    }

    /// The commit of each line, once Git answered.
    pub fn blame(&self) -> Option<&Blame> {
        self.blame.known.as_deref()
    }

    pub fn set_inline_blame(&mut self, on: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.blame.inline, on) != on {
            self.blame.inline_line = None;
            self.blame.cursor_line = None;
            self.refresh_blame(Duration::ZERO, cx);
            self.blame_after_move(cx);
            cx.notify();
        }
    }

    /// This tab is the file as a commit left it, with its blame.
    pub fn set_revision(
        &mut self,
        repository: Repository,
        revision: Revision,
        cx: &mut Context<Self>,
    ) {
        self.blame.revision = Some((repository, revision));
        self.blame.column = true;
        self.refresh_blame(Duration::ZERO, cx);
        cx.notify();
    }

    pub fn revision(&self) -> Option<&Revision> {
        self.blame.revision.as_ref().map(|(_, revision)| revision)
    }

    /// Asks Git who changed each line. Called when the file is opened, edited or saved, and when
    /// there is a new commit.
    pub fn refresh_blame(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let column = self.blame.column;
        if !column && !self.blame.inline && !self.lens_wants_blame() {
            self.blame.asking = Task::ready(());
            self.blame.known = None;
            return;
        }
        let revision = self.blame.revision.clone();
        self.blame.asking = cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let asked = this.read_with(cx, |this, cx| (this.document().clone(), this.text(cx)));
            let Ok((document, text)) = asked else { return };
            let source = text.clone();
            let blaming = cx.background_spawn(async move {
                let path = document.path();
                let (repository, blame) = match revision {
                    Some((repository, revision)) => {
                        let blame = repository.blame_revision(&revision).ok()?;
                        (repository, blame)
                    }
                    None => {
                        let repository = Repository::find(path.parent()?).ok().flatten()?;
                        let blame = repository.blame(path, &document.encoded(&source));
                        (repository, blame.ok().flatten()?)
                    }
                };
                // Only the tips of the column show them.
                let messages = match column {
                    true => repository.messages(blame.commits()).unwrap_or_default(),
                    false => HashMap::new(),
                };
                Some((blame, messages))
            });
            let known = blaming.await;
            this.update(cx, |this, cx| {
                if this.text(cx) != text {
                    return;
                }
                this.update_lens_history(known.as_ref().map(|(blame, _)| blame));
                let (blame, messages) = known.unzip();
                this.blame.known = blame.map(Rc::new);
                let messages = messages.into_iter().flatten();
                this.blame.messages =
                    Rc::new(messages.map(|(hash, text)| (hash, text.into())).collect());
                cx.notify();
            })
            .ok();
        });
    }

    pub(super) fn blame_after_edit(&mut self, cx: &mut Context<Self>) {
        self.blame.inline_line = None;
        self.blame.cursor_line = None;
        self.refresh_blame(BLAME_DELAY, cx);
    }

    /// Lines came or went: the others keep their commits.
    pub(super) fn move_blame(&mut self, line: u32, removed: u32, added: u32) {
        if let Some(blame) = &mut self.blame.known {
            Rc::make_mut(blame).move_lines(line + 1, removed, added);
        }
    }

    /// The text after the line follows the cursor, once it stops.
    pub(super) fn blame_after_move(&mut self, cx: &mut Context<Self>) {
        if !self.blame.inline {
            return;
        }
        let line = self.editor.read(cx).cursor_position().line;
        if self.blame.cursor_line == Some(line) {
            return;
        }
        self.blame.cursor_line = Some(line);
        self.blame.inline_line = None;
        self.blame.waiting = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(INLINE_DELAY).await;
            this.update(cx, |this, cx| {
                this.blame.inline_line = Some(line);
                cx.notify();
            })
            .ok();
        });
    }

    /// `Ana, há 3 dias • Corrige o frete`.
    pub fn inline_blame(&self) -> Option<String> {
        let line = self.blame.inline_line?;
        let blame = self.blame.known.as_ref()?;
        if line as usize >= blame.line_count() {
            return None;
        }
        Some(match blame.commit_at(line) {
            Some(commit) => {
                let when = ago(commit.time, Timestamp::now());
                format!("{}, {when} • {}", commit.author, commit.subject)
            }
            None => "Não confirmado".to_owned(),
        })
    }

    /// The room the column takes from the code.
    pub(super) fn blame_width(&self, cx: &App) -> Pixels {
        // The split view has two editors, and the column would only follow the first.
        match self.blame.column && self.split.is_none() {
            true => ui_px(WIDTH, cx),
            false => px(0.),
        }
    }

    /// Goes over the editor, after the end of the line.
    pub(super) fn render_inline_blame(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let text = self.inline_blame()?;
        let corner = self.code_top.get()?;
        let editor = self.editor.read(cx);
        let end = editor.text().line_end_offset(self.blame.inline_line? as usize);
        let bounds = editor.range_to_bounds(&(end..end))?;
        let left = bounds.right() - corner.x + code_size(cx) * 2.;
        Some(
            div()
                .id("inline-blame")
                .aria_label(text.clone())
                .absolute()
                .top(bounds.top() - corner.y)
                .left(left)
                .h(bounds.size.height)
                .flex()
                .items_center()
                .whitespace_nowrap()
                .text_size(code_size(cx) * FONT_SCALE)
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .test_support()
                .into_any_element(),
        )
    }

    /// Where the lines are, to know whether the column has to be drawn again.
    fn blame_rows(&self, cx: &App) -> Option<(usize, Bounds<Pixels>)> {
        let editor = self.editor.read(cx);
        let first = editor.visible_row_range()?.start;
        Some((first, editor.row_bounds(first)?))
    }

    pub(super) fn render_blame_column(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let width = self.blame_width(cx);
        if width == px(0.) {
            return None;
        }
        // The rows are known from the last drawing: if this one moves them, draw again.
        let (panel, used, corner) = (cx.entity(), self.blame_rows(cx), self.blame.corner.clone());
        let known_corner = corner.get();
        let check = canvas(
            move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                corner.set(Some(bounds.origin));
                if panel.read(cx).blame_rows(cx) != used || known_corner != corner.get() {
                    window.on_next_frame(move |_, cx| panel.update(cx, |_, cx| cx.notify()));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let rows = known_corner.map(|corner| self.render_blame_blocks(corner, cx));
        Some(
            div()
                .id("blame-column")
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(width)
                .overflow_hidden()
                .bg(editor_background(cx))
                .border_1()
                .border_color(cx.theme().border)
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(code_size(cx) * FONT_SCALE)
                .child(check)
                .children(rows.into_iter().flatten())
                .into_any_element(),
        )
    }

    fn render_blame_blocks(
        &self,
        corner: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(blame) = self.blame.known.clone() else { return Vec::new() };
        let editor = self.editor.read(cx);
        let visible = editor.visible_row_range().unwrap_or(0..0);
        let mut blocks = Vec::new();
        for block in blame.blocks() {
            let lines = (block.lines.start as usize).max(visible.start)
                ..(block.lines.end as usize).min(visible.end);
            // Folded lines are not on the screen.
            let mut bounds = lines.filter_map(|line| editor.row_bounds(line));
            let Some(first) = bounds.next() else { continue };
            let last = bounds.last().unwrap_or(first);
            let height = last.bottom() - first.top();
            blocks.push((
                block.lines.start,
                first.top() - corner.y,
                height,
                first.size.height,
                block.commit.cloned(),
            ));
        }
        let blocks = blocks.into_iter().map(|(line, top, height, line_height, commit)| {
            self.render_blame_block(line, top, height, line_height, &blame, commit, cx)
        });
        blocks.collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_blame_block(
        &self,
        line: u32,
        top: Pixels,
        height: Pixels,
        line_height: Pixels,
        blame: &Blame,
        commit: Option<Commit>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let block = div()
            .id(("blame", line as usize))
            .absolute()
            .top(top)
            .left_0()
            .w_full()
            .h(height)
            .border_b_1()
            .border_color(editor_background(cx));
        let Some(commit) = commit else {
            return block
                .aria_label(format!("Blame da linha {}: não confirmado", line + 1))
                .bg(cx.theme().muted)
                .child(h_flex().h(line_height).px_2().text_color(muted).child("Não confirmado"))
                .test_support()
                .into_any_element();
        };
        let tip = match self.blame.messages.get(&commit.hash) {
            Some(message) => message.clone(),
            None => commit.subject.clone().into(),
        };
        let before = blame.before(&commit.hash).cloned();
        let (this, hash, shown) = (cx.weak_entity(), commit.hash.clone(), commit.clone());
        let label = format!("Blame da linha {}: {}, {}", line + 1, commit.author, commit.subject);
        block
            .aria_label(label)
            .cursor_pointer()
            .bg(age_color(blame.age(&commit), cx))
            .hover(|block| block.opacity(0.85))
            .child(
                h_flex()
                    .h(line_height)
                    .px_2()
                    .gap_2()
                    .child(div().flex_none().child(commit.short_hash().to_owned()))
                    .child(div().flex_1().min_w_0().truncate().child(commit.author.clone()))
                    .child(div().flex_none().child(date(&commit))),
            )
            .tooltip(move |window, cx| {
                let tip = tip.clone();
                let tip =
                    move |_: &mut Window, _: &mut App| div().max_w(ui(420.)).child(tip.clone());
                Tooltip::element(tip).build(window, cx)
            })
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(DocumentEvent::CommitDetails(shown.hash.clone()));
            }))
            .test_support()
            .context_menu(move |menu, _, _| {
                let details = (this.clone(), hash.clone());
                let (older, copied) = ((this.clone(), before.clone()), hash.clone());
                menu.item(PopupMenuItem::new("Exibir detalhes do commit").on_click(
                    move |_, _, cx| {
                        let (this, hash) = &details;
                        let event = DocumentEvent::CommitDetails(hash.clone());
                        this.update(cx, |_, cx| cx.emit(event)).ok();
                    },
                ))
                .item(
                    PopupMenuItem::new("Anotar a revisão anterior")
                        .disabled(older.1.is_none())
                        .on_click(move |_, _, cx| {
                            let (this, before) = &older;
                            if let Some(before) = before.clone() {
                                let event = DocumentEvent::OpenRevision(before);
                                this.update(cx, |_, cx| cx.emit(event)).ok();
                            }
                        }),
                )
                .separator()
                .item(PopupMenuItem::new("Copiar hash").on_click(
                    move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    },
                ))
            })
            .into_any_element()
    }
}
