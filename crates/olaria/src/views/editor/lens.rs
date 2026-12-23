//! CodeLens (OLARIA-047): a line of indicators above each type and member of a C# tab, with the
//! references, the tests, who changed it last and how many commits did.
//!
//! The editor leaves a blank row above the member and the indicators are drawn over it, like a
//! peek. Only what is on the screen is asked, and an answer stays until the next one comes, so
//! nothing blinks while the user types.

mod balloon;

use std::{
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use anyhow::Result;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, InteractiveElement as _,
    IntoElement as _, MouseButton, ParentElement as _, Pixels, Point,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, TestSupportExt as _, Window,
    canvas,
    component::{
        ActiveTheme as _, Icon, h_flex,
        input::{Rope, RopeExt as _},
    },
    div, point, px,
};
use jiff::Timestamp;
use olaria_core::{
    dotnet::testing::{Outcome, TestId, TestMethod},
    language::lens::{
        LensOptions, Member, ago, changes_label, members, references_label, tests_using,
    },
    vcs::git::{History, Repository},
};

use super::{DocumentPanel, TestsPanel, guides, tests::outcome_icon};
use crate::theme::{code_size, ui};
use balloon::Balloon;

/// Pause after typing before the members are read again. Until then they move with the text.
const MEMBERS_DELAY: Duration = Duration::from_millis(150);
/// Pause before asking the server and Git about the new text.
const ANSWERS_DELAY: Duration = Duration::from_millis(800);
/// Size of the indicators, compared to the code.
const FONT_SCALE: f32 = 0.82;

/// A use of a symbol: the file and where, as the server counts.
pub type Use = (PathBuf, Range<(u32, u32)>);

/// Who knows where each member is used, like Roslyn for C#.
pub trait LensSource {
    /// The uses of what is declared at `place`. `None` when it cannot answer now, like before the
    /// server starts.
    fn uses(&self, text: &Rope, place: (u32, u32), cx: &mut App) -> Option<Task<Result<Vec<Use>>>>;
}

/// One indicator of the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indicator {
    References,
    Tests,
    Author,
    Changes,
}

struct Lens {
    member: Member,
    /// `None` until the first answer.
    uses: Option<Rc<Vec<Use>>>,
    tests: Vec<TestId>,
    /// `None` when Git does not know the file.
    history: Option<History>,
    /// Something changed since the last answer.
    stale: bool,
}

impl Lens {
    fn new(member: Member) -> Self {
        Self { member, uses: None, tests: Vec::new(), history: None, stale: true }
    }
}

pub(super) struct LensState {
    source: Option<Rc<dyn LensSource>>,
    options: LensOptions,
    lenses: Vec<Lens>,
    tests: Option<(Entity<TestsPanel>, Subscription)>,
    /// The tests as last seen, to look for the ones that use each member.
    known_tests: Arc<Vec<TestMethod>>,
    balloon: Option<Balloon>,
    /// `Alt+2` came before the answer about this member.
    opening: Option<u32>,
    reading: Task<()>,
    asking: Option<Task<()>>,
    blaming: Task<()>,
}

impl LensState {
    pub(super) fn new() -> Self {
        Self {
            source: None,
            options: LensOptions { enabled: false, ..LensOptions::default() },
            lenses: Vec::new(),
            tests: None,
            known_tests: Arc::default(),
            balloon: None,
            opening: None,
            reading: Task::ready(()),
            asking: None,
            blaming: Task::ready(()),
        }
    }

    /// The lines with a row left above them, in order.
    pub(super) fn lines(&self) -> Vec<u32> {
        self.lenses.iter().map(|lens| lens.member.line).collect()
    }
}

fn read_text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Where things are on the screen, as last drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Geometry {
    /// Of the element over the editor.
    origin: Point<Pixels>,
    column_zero: Pixels,
    text_left: Pixels,
    line_height: Pixels,
    scroll: Pixels,
    padding: Pixels,
}

impl DocumentPanel {
    /// Who answers about the members of this tab, or `None` to leave the code without the lines.
    pub fn set_lens_source(
        &mut self,
        source: Option<Rc<dyn LensSource>>,
        options: LensOptions,
        cx: &mut Context<Self>,
    ) {
        let is_code = self.document().path().extension().is_some_and(|it| it == "cs");
        self.lens.source = source.filter(|_| is_code && !self.is_metadata());
        self.set_lens_options(options, cx);
    }

    /// The tests of the solution and their results.
    pub fn set_lens_tests(&mut self, tests: &Entity<TestsPanel>, cx: &mut Context<Self>) {
        let changed = cx.observe(tests, |this, _, cx| this.lens_tests_changed(cx));
        self.lens.tests = Some((tests.clone(), changed));
        self.lens_tests_changed(cx);
    }

    fn lens_tests_changed(&mut self, cx: &mut Context<Self>) {
        let Some((tests, _)) = &self.lens.tests else { return };
        let tests = tests.read(cx).tests();
        if *self.lens.known_tests != tests {
            self.lens.known_tests = Arc::new(tests.to_vec());
            self.refresh_uses(cx);
        }
        cx.notify();
    }

    pub fn set_lens_options(&mut self, mut options: LensOptions, cx: &mut Context<Self>) {
        options.enabled &= self.lens.source.is_some();
        if options == self.lens.options {
            return;
        }
        let shown = self.lens.options.shows();
        self.lens.options = options;
        match (shown, self.lens.options.shows()) {
            // Before the first drawing, so the code does not jump when a file opens.
            (false, true) => {
                let members = members(&self.text(cx));
                self.set_members(members, cx);
            }
            (true, false) => {
                self.lens.balloon = None;
                self.lens.reading = Task::ready(());
                self.set_members(Vec::new(), cx);
            }
            _ => {}
        }
        self.refresh_uses(cx);
        self.refresh_blame(Duration::ZERO, cx);
        cx.notify();
    }

    /// Keeps what is known about the members that are still there.
    fn set_members(&mut self, members: Vec<Member>, cx: &mut Context<Self>) {
        let before = self.lens.lines();
        let mut old = std::mem::take(&mut self.lens.lenses);
        self.lens.lenses = members
            .into_iter()
            .map(|member| {
                // Overloads have the same name: the first that is left is the one in order.
                match old.iter().position(|lens| lens.member.name == member.name) {
                    Some(index) => Lens { member, stale: true, ..old.remove(index) },
                    None => Lens::new(member),
                }
            })
            .collect();
        if self.lens.lines() != before {
            self.make_room(cx);
        }
        cx.notify();
    }

    /// Lines that came or went above a member take it with them, before the text is read again.
    pub(super) fn move_lenses(
        &mut self,
        line: u32,
        removed: u32,
        added: u32,
        cx: &mut Context<Self>,
    ) {
        let moved = |at: u32| match at > line {
            true => (at + added).saturating_sub(removed).max(line),
            false => at,
        };
        for lens in &mut self.lens.lenses {
            lens.member.line = moved(lens.member.line);
            lens.member.lines = moved(lens.member.lines.start)..moved(lens.member.lines.end);
        }
        self.lens.lenses.dedup_by_key(|lens| lens.member.line);
        self.make_room(cx);
    }

    pub(super) fn lens_after_edit(&mut self, cx: &mut Context<Self>) {
        if !self.lens.options.shows() {
            return;
        }
        self.lens.balloon = None;
        self.lens.asking = None;
        self.lens.reading = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MEMBERS_DELAY).await;
            let Ok(text) = this.read_with(cx, |this, cx| this.text(cx)) else { return };
            let source = text.clone();
            let members = cx.background_spawn(async move { members(&source) }).await;
            this.update(cx, |this, cx| {
                if this.text(cx) == text {
                    this.set_members(members, cx);
                }
            })
            .ok();
            cx.background_executor().timer(ANSWERS_DELAY).await;
            this.update(cx, |this, cx| {
                this.refresh_uses(cx);
                this.refresh_blame(Duration::ZERO, cx);
            })
            .ok();
        });
    }

    /// The server knows more than before.
    pub fn refresh_uses(&mut self, cx: &mut Context<Self>) {
        for lens in &mut self.lens.lenses {
            lens.stale = true;
        }
        self.lens.asking = None;
        self.ask_uses(cx);
    }

    /// Asks about the members on the screen, one at a time.
    pub(super) fn ask_uses(&mut self, cx: &mut Context<Self>) {
        let options = &self.lens.options;
        if self.lens.asking.is_some()
            || !options.enabled
            || !(options.references || options.tests)
            || self.next_stale(cx).is_none()
        {
            return;
        }
        let Some(source) = self.lens.source.clone() else { return };
        self.lens.asking = Some(cx.spawn(async move |this, cx| {
            loop {
                let asked = this.update(cx, |this, cx| {
                    let member = this.next_stale(cx)?;
                    let text = this.editor.read(cx).text().clone();
                    let task = source.uses(&text, (member.line, member.column), cx)?;
                    Some((member, text, task, this.lens.known_tests.clone()))
                });
                let Some((member, text, task, tests)) = asked.ok().flatten() else { break };
                let answer = task.await.map(|mut uses| {
                    // A file of two projects comes twice.
                    uses.sort_by(|a, b| (&a.0, a.1.start).cmp(&(&b.0, b.1.start)));
                    uses.dedup();
                    uses
                });
                let found = match &answer {
                    Ok(uses) if !tests.is_empty() => {
                        let mut places: Vec<_> = uses
                            .iter()
                            .map(|(path, range)| (path.clone(), range.start.0))
                            .collect();
                        let path =
                            this.read_with(cx, |this, _| this.document().path().to_path_buf());
                        // A test is also about itself.
                        places.extend(path.ok().map(|path| (path, member.line)));
                        cx.background_spawn(async move { tests_using(&places, &tests, read_text) })
                            .await
                    }
                    _ => Vec::new(),
                };
                let current = this.update(cx, |this, cx| {
                    if *this.editor.read(cx).text() != text {
                        return false;
                    }
                    let lens = this.lens.lenses.iter_mut().find(|lens| lens.member == member);
                    if let Some(lens) = lens {
                        lens.stale = false;
                        if let Ok(uses) = answer {
                            lens.uses = Some(Rc::new(uses));
                            lens.tests = found;
                        }
                    }
                    if this.lens.opening == Some(member.line) {
                        this.lens.opening = None;
                        this.show_uses(member.line, cx);
                    }
                    cx.notify();
                    true
                });
                if !current.unwrap_or(false) {
                    break;
                }
            }
            this.update(cx, |this, _| this.lens.asking = None).ok();
        }));
    }

    /// The first member on the screen without a new answer. The one `Alt+2` waits for goes first.
    fn next_stale(&self, cx: &App) -> Option<Member> {
        let stale = || self.lens.lenses.iter().filter(|lens| lens.stale);
        let wanted = stale().find(|lens| Some(lens.member.line) == self.lens.opening);
        let visible = self.editor.read(cx).visible_row_range().unwrap_or(0..0);
        let shown = || stale().find(|lens| visible.contains(&(lens.member.line as usize)));
        wanted.or_else(shown).map(|lens| lens.member.clone())
    }

    /// Asks Git who changed each member. Called when the file is opened, edited or saved, and
    /// when there is a new commit.
    pub fn refresh_blame(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if !self.lens.options.enabled || !self.lens.options.shows_git() {
            self.lens.blaming = Task::ready(());
            return;
        }
        self.lens.blaming = cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let asked = this.read_with(cx, |this, cx| (this.document().clone(), this.text(cx)));
            let Ok((document, text)) = asked else { return };
            let source = text.clone();
            let blaming = cx.background_spawn(async move {
                let path = document.path();
                let repository = Repository::find(path.parent()?).ok().flatten()?;
                repository.blame(path, &document.encoded(&source)).ok().flatten()
            });
            let blame = blaming.await;
            this.update(cx, |this, cx| {
                if this.text(cx) != text {
                    return;
                }
                for lens in &mut this.lens.lenses {
                    let lines = lens.member.lines.clone();
                    lens.history = blame.as_ref().map(|blame| blame.history(lines));
                }
                cx.notify();
            })
            .ok();
        });
    }

    /// What the indicators of a line say, in order.
    fn indicators(&self, lens: &Lens, cx: &App) -> Vec<(Indicator, String, Option<Icon>)> {
        let options = &self.lens.options;
        let mut found = Vec::new();
        if options.references {
            // Like Visual Studio while it counts.
            let label = lens.uses.as_ref().map(|uses| references_label(uses.len()));
            found.push((
                Indicator::References,
                label.unwrap_or_else(|| "- referências".to_owned()),
                None,
            ));
        }
        if let Some((tests, _)) = &self.lens.tests
            && options.tests
            && !lens.tests.is_empty()
        {
            let tests = tests.read(cx);
            let outcomes: Vec<_> = lens.tests.iter().filter_map(|id| tests.outcome(id)).collect();
            let passed = outcomes.iter().filter(|it| **it == Outcome::Passed).count();
            let (icon, color) = outcome_icon(outcomes.into_iter().min(), cx);
            found.push((
                Indicator::Tests,
                format!("{passed}/{}", lens.tests.len()),
                Some(Icon::new(icon).text_color(color)),
            ));
        }
        if let Some(history) = &lens.history {
            let author = match history.commits.first() {
                _ if history.uncommitted => Some("Você, não confirmado".to_owned()),
                Some(last) => {
                    Some(format!("{}, {}", last.author, ago(last.time, Timestamp::now())))
                }
                None => None,
            };
            if options.author {
                found.extend(author.map(|author| (Indicator::Author, author, None)));
            }
            if options.changes && !history.commits.is_empty() {
                let label = changes_label(history.commits.len());
                found.push((Indicator::Changes, label, None));
            }
        }
        found
    }

    /// The members with a line above them and what it says, for the tests.
    pub fn lens_texts(&self, cx: &App) -> Vec<(String, Vec<String>)> {
        let lenses = self.lens.lenses.iter();
        lenses
            .map(|lens| {
                let said = self.indicators(lens, cx).into_iter().map(|(_, label, _)| label);
                (lens.member.name.clone(), said.collect())
            })
            .collect()
    }

    /// The scroll that shows the same code in an editor without the rows left above the members,
    /// like the other half of a divided tab.
    pub fn scroll_of_code(&self, cx: &App) -> Point<Pixels> {
        let editor = self.editor.read(cx);
        let mut scroll = editor.scroll_offset();
        let Some(height) = editor.line_height() else { return scroll };
        let top = -scroll.y / height;
        let map = editor.display_map();
        let rows = self.lens.lenses.iter().filter_map(|lens| {
            Some(map.buffer_line_to_display_row_range(lens.member.line as usize)?.start)
        });
        // The row of a member is right before it.
        scroll.y += height * rows.filter(|row| *row as f32 <= top).count() as f32;
        scroll
    }

    fn measure_lenses(&self, origin: Option<Point<Pixels>>, cx: &App) -> Option<Geometry> {
        let (editor, origin) = (self.editor.read(cx), origin?);
        Some(Geometry {
            origin,
            column_zero: guides::column_zero(editor)?,
            text_left: editor.input_bounds().left() + editor.text_origin_offset()?,
            line_height: editor.line_height()?,
            scroll: editor.scroll_offset().y,
            padding: editor.input_bounds().top() - origin.y,
        })
    }

    /// Goes over the editor, on the rows left above the members.
    pub(super) fn render_lenses(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.lens.lenses.is_empty() {
            return None;
        }
        let used = self.measure_lenses(self.code_top.get(), cx);
        // What is known here is from the last drawing: if this one moves things, draw again.
        let panel = cx.entity();
        let check = canvas(
            move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                let now = panel.read(cx).measure_lenses(Some(bounds.origin), cx);
                if now != used {
                    window.on_next_frame(move |_, cx| panel.update(cx, |_, cx| cx.notify()));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let layer = div().absolute().top_0().left_0().size_full().child(check);
        let Some(geometry) = used else { return Some(layer.into_any_element()) };
        let rows = self.render_rows(geometry, window, cx);
        let left = geometry.text_left - geometry.origin.x;
        let rows = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(left)
            .right(ui(16.))
            .overflow_hidden()
            .children(rows);
        Some(
            layer
                .child(rows)
                .children(self.render_balloon(geometry, window, cx))
                .into_any_element(),
        )
    }

    /// The top left corner of a lens, in the window.
    fn lens_corner(
        &self,
        line: u32,
        geometry: Geometry,
        window: &Window,
        cx: &App,
    ) -> Option<Point<Pixels>> {
        let editor = self.editor.read(cx);
        let row = editor.display_map().buffer_line_to_display_row_range(line as usize)?.start;
        let row = row.checked_sub(1)?;
        let tab = editor.indent_tab_size().tab_size;
        let text = editor.text();
        let start = text.line_start_offset(line as usize);
        let indent = text
            .slice(start..text.line_end_offset(line as usize))
            .chars()
            .take_while(|c| c.is_whitespace());
        let columns =
            indent.fold(0, |at, c| if c == '\t' { (at / tab.max(1) + 1) * tab } else { at + 1 });
        let y = geometry.origin.y
            + geometry.padding
            + geometry.line_height * row as f32
            + geometry.scroll;
        let x = guides::guide_x(geometry.column_zero, guides::char_width(window, cx), columns);
        Some(point(x, y))
    }

    fn render_rows(
        &self,
        geometry: Geometry,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let visible = self.editor.read(cx).visible_row_range().unwrap_or(0..0);
        let muted = cx.theme().muted_foreground;
        let strong = cx.theme().foreground;
        let mut rows = Vec::new();
        for lens in &self.lens.lenses {
            let line = lens.member.line;
            if !visible.contains(&(line as usize)) {
                continue;
            }
            let Some(corner) = self.lens_corner(line, geometry, window, cx) else { continue };
            let name = &lens.member.name;
            let mut parts: Vec<AnyElement> = Vec::new();
            for (indicator, label, icon) in self.indicators(lens, cx) {
                if !parts.is_empty() {
                    parts.push(div().px_1().child("|").into_any_element());
                }
                let what = match indicator {
                    Indicator::Tests => format!("{name}: {label} testes passando"),
                    _ => format!("{name}: {label}"),
                };
                parts.push(
                    h_flex()
                        .id((indicator.id(), line as usize))
                        .aria_label(what)
                        .test_support()
                        .gap_1()
                        .cursor_pointer()
                        .hover(move |part| part.text_color(strong).underline())
                        // The click is not for the code behind.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_balloon(line, indicator, cx);
                        }))
                        .children(icon.map(|icon| icon.size(code_size(cx) * FONT_SCALE)))
                        .child(label)
                        .into_any_element(),
                );
            }
            rows.push(
                h_flex()
                    .absolute()
                    .top(corner.y - geometry.origin.y)
                    .left(corner.x - geometry.text_left)
                    .h(geometry.line_height)
                    .items_end()
                    .whitespace_nowrap()
                    .text_size(code_size(cx) * FONT_SCALE)
                    .text_color(muted)
                    .pb(px(1.))
                    .children(parts)
                    .into_any_element(),
            );
        }
        rows
    }
}

impl Indicator {
    fn id(self) -> &'static str {
        match self {
            Self::References => "lens-references",
            Self::Tests => "lens-tests",
            Self::Author => "lens-author",
            Self::Changes => "lens-changes",
        }
    }
}
