//! The balloon of an indicator: the references, the tests or the commits of a member.

use std::{cell::Cell, collections::HashMap};

use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, ScrollHandle, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Window, anchored,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        scroll::ScrollableElement as _,
        v_flex,
    },
    deferred, div, point,
    prelude::FluentBuilder as _,
    px,
};
use jiff::Timestamp;
use olaria_core::{
    dotnet::testing::{Outcome, TestId},
    editing::{edits, search::SearchResults},
    language::lens::{ago, changes_label, references_label},
    vcs::git::Commit,
};

use super::{super::DocumentEvent, DocumentPanel, Geometry, Indicator, outcome_icon};
use crate::theme::{ui, ui_px};

/// Tallest list, before it scrolls.
const MAX_HEIGHT: f32 = 280.;
const WIDTH: f32 = 560.;

enum Contents {
    References(SearchResults),
    Tests(Vec<TestId>),
    Commits { commits: Vec<Commit>, uncommitted: bool },
}

impl Contents {
    /// How many things there are to choose.
    fn len(&self) -> usize {
        match self {
            Self::References(found) => found.matches,
            Self::Tests(tests) => tests.len(),
            Self::Commits { commits, .. } => commits.len(),
        }
    }

    /// The place in the list of the chosen thing, which also has a row for each file.
    fn row(&self, selected: usize) -> usize {
        let Self::References(found) = self else { return selected };
        let mut before = 0;
        for (file, matches) in found.files.iter().enumerate() {
            before += matches.lines.len();
            if selected < before {
                return selected + file + 1;
            }
        }
        selected
    }
}

pub(super) struct Balloon {
    /// Of the member, starting at 0.
    line: u32,
    contents: Contents,
    selected: usize,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// Takes the focus when first drawn: the references arrive without a window to ask for it.
    is_new: Cell<bool>,
}

impl DocumentPanel {
    /// "Mostrar referências" (`Alt+2`): the balloon of the member the cursor is in.
    pub(in super::super) fn show_lens_references(&mut self, cx: &mut Context<Self>) {
        let line = self.cursor(cx).0 - 1;
        let mut around = self.lens.lenses.iter().filter(|lens| lens.member.lines.contains(&line));
        // The innermost starts last.
        let Some(line) = around.next_back().map(|lens| lens.member.line) else { return };
        self.open_balloon(line, Indicator::References, cx);
    }

    pub(super) fn open_balloon(&mut self, line: u32, indicator: Indicator, cx: &mut Context<Self>) {
        let Some(lens) = self.lens.lenses.iter().find(|lens| lens.member.line == line) else {
            return;
        };
        let contents = match indicator {
            Indicator::References => {
                match lens.uses.is_some() {
                    true => self.show_uses(line, cx),
                    false => {
                        self.lens.opening = Some(line);
                        self.ask_uses(cx);
                    }
                }
                return;
            }
            Indicator::Tests => Contents::Tests(lens.tests.clone()),
            Indicator::Author | Indicator::Changes => {
                let history = lens.history.clone().unwrap_or_default();
                Contents::Commits { commits: history.commits, uncommitted: history.uncommitted }
            }
        };
        self.show_balloon(line, contents, cx);
    }

    fn show_balloon(&mut self, line: u32, contents: Contents, cx: &mut Context<Self>) {
        self.lens.balloon = Some(Balloon {
            line,
            contents,
            selected: 0,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            is_new: Cell::new(true),
        });
        cx.notify();
    }

    /// Reads the lines of the references and shows them.
    pub(super) fn show_uses(&mut self, line: u32, cx: &mut Context<Self>) {
        let lens = self.lens.lenses.iter().find(|lens| lens.member.line == line);
        let Some(uses) = lens.and_then(|lens| lens.uses.clone()) else { return };
        let uses = uses.to_vec();
        // The text of the other tabs may not be saved, but then the server says so again soon.
        let path = self.document().path().to_path_buf();
        let unsaved = HashMap::from([(path, self.text(cx).to_string())]);
        let describing =
            cx.background_spawn(async move { edits::describe_locations(&uses, &unsaved) });
        cx.spawn(async move |this, cx| {
            let found = describing.await;
            this.update(cx, |this, cx| {
                this.show_balloon(line, Contents::References(found), cx);
            })
            .ok();
        })
        .detach();
    }

    pub(in super::super) fn close_balloon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(balloon) = self.lens.balloon.take() else { return };
        if balloon.focus.is_focused(window) {
            self.focus(window, cx);
        }
        cx.notify();
    }

    fn select_in_balloon(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(balloon) = &mut self.lens.balloon else { return };
        balloon.selected = index.min(balloon.contents.len().saturating_sub(1));
        balloon.scroll.scroll_to_item(balloon.contents.row(balloon.selected));
        cx.notify();
    }

    fn on_balloon_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(balloon) = &self.lens.balloon else { return };
        let selected = balloon.selected;
        match event.keystroke.key.as_str() {
            "up" => self.select_in_balloon(selected.saturating_sub(1), cx),
            "down" => self.select_in_balloon(selected + 1, cx),
            "enter" => self.open_from_balloon(selected, window, cx),
            "escape" => self.close_balloon(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Goes to a reference, to a test or to what a commit changed.
    fn open_from_balloon(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(balloon) = &self.lens.balloon else { return };
        let event = match &balloon.contents {
            Contents::References(found) => {
                let mut places = found.files.iter().flat_map(|file| {
                    file.lines.iter().map(|line| (file.path.clone(), (line.line, line.column)))
                });
                places.nth(index).map(|(path, place)| DocumentEvent::Open(path, place))
            }
            Contents::Tests(tests) => tests.get(index).and_then(|id| {
                let test = self.lens.known_tests.iter().find(|test| test.id == *id)?;
                Some(DocumentEvent::Open(test.file.clone(), (test.line as u32, 0)))
            }),
            Contents::Commits { commits, .. } => {
                commits.get(index).cloned().map(DocumentEvent::ShowCommit)
            }
        };
        let Some(event) = event else { return };
        self.close_balloon(window, cx);
        cx.emit(event);
    }

    pub(super) fn render_balloon(
        &self,
        geometry: Geometry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let balloon = self.lens.balloon.as_ref()?;
        let corner = self.lens_corner(balloon.line, geometry, window, cx)?;
        if balloon.is_new.take() {
            let focus = balloon.focus.clone();
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        let title = match &balloon.contents {
            Contents::References(found) => references_label(found.matches),
            Contents::Tests(tests) => {
                format!("{}/{} passando", self.passed(tests, cx), tests.len())
            }
            Contents::Commits { commits, uncommitted: true } if commits.is_empty() => {
                "Ainda não confirmado".to_owned()
            }
            Contents::Commits { commits, uncommitted } => {
                let more = if *uncommitted { " e linhas não confirmadas" } else { "" };
                format!("{}{more}", changes_label(commits.len()))
            }
        };
        let rows = self.balloon_rows(balloon, cx);
        let run = match &balloon.contents {
            Contents::Tests(tests) => {
                let tests = tests.clone();
                Some(h_flex().flex_none().p_1().border_t_1().border_color(cx.theme().border).child(
                    Button::new("lens-run-tests").ghost().small().label("Executar").on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.close_balloon(window, cx);
                            cx.emit(DocumentEvent::RunTests(tests.clone()));
                        }),
                    ),
                ))
            }
            _ => None,
        };
        let content = v_flex()
            .id("lens-balloon")
            .key_context("Lens")
            .aria_label(format!("CodeLens: {title}"))
            .test_support()
            .track_focus(&balloon.focus)
            .on_key_down(cx.listener(Self::on_balloon_key))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_balloon(window, cx)))
            .occlude()
            .w(ui(WIDTH))
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .text_size(ui(12.))
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .shadow_md()
            .child(
                div()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .font_semibold()
                    .child(title),
            )
            .child(
                div()
                    .relative()
                    .child(
                        v_flex()
                            .id("lens-list")
                            .max_h(ui(MAX_HEIGHT))
                            .overflow_y_scroll()
                            .track_scroll(&balloon.scroll)
                            .children(rows),
                    )
                    .vertical_scrollbar(&balloon.scroll),
            )
            .children(run);
        let place = point(corner.x, corner.y + geometry.line_height + ui_px(2., cx));
        let anchored = anchored().position(place).snap_to_window_with_margin(px(8.)).child(content);
        Some(deferred(anchored).with_priority(1).into_any_element())
    }

    fn passed(&self, tests: &[TestId], cx: &App) -> usize {
        let Some((panel, _)) = &self.lens.tests else { return 0 };
        let panel = panel.read(cx);
        tests.iter().filter(|id| panel.outcome(id) == Some(Outcome::Passed)).count()
    }

    fn balloon_rows(&self, balloon: &Balloon, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let mono = cx.theme().mono_font_family.clone();
        let row = |index: usize, label: String, cx: &mut Context<Self>| {
            h_flex()
                .id(("lens-row", index))
                .aria_label(label)
                .test_support()
                .flex_none()
                .h(ui(24.))
                .px_2()
                .gap_2()
                .cursor_pointer()
                .when(index == balloon.selected, |row| row.bg(cx.theme().list_active))
        };
        match &balloon.contents {
            Contents::References(found) => {
                let mut rows = Vec::new();
                let mut index = 0;
                for file in &found.files {
                    let name = file.path.file_name().unwrap_or_default().to_string_lossy();
                    rows.push(
                        h_flex()
                            .flex_none()
                            .h(ui(24.))
                            .px_2()
                            .gap_1()
                            .child(div().font_semibold().child(name.clone().into_owned()))
                            .child(div().text_color(muted).child(format!("({})", file.lines.len())))
                            .into_any_element(),
                    );
                    for line in &file.lines {
                        let (at, number) = (index, line.line + 1);
                        index += 1;
                        let label = format!("{name}, linha {number}: {}", line.text.trim_end());
                        rows.push(
                            row(at, label, cx)
                                .pl_6()
                                .font_family(mono.clone())
                                .on_click(cx.listener(
                                    move |this, event: &ClickEvent, window, cx| {
                                        match event.click_count() {
                                            // One click chooses, as in Visual Studio.
                                            ..2 => this.select_in_balloon(at, cx),
                                            _ => this.open_from_balloon(at, window, cx),
                                        }
                                    },
                                ))
                                .child(
                                    div().flex_none().text_color(muted).child(number.to_string()),
                                )
                                .child(div().min_w_0().truncate().child(line.text.clone()))
                                .into_any_element(),
                        );
                    }
                }
                rows
            }
            Contents::Tests(tests) => {
                let panel = self.lens.tests.as_ref().map(|(panel, _)| panel.clone());
                tests
                    .iter()
                    .enumerate()
                    .map(|(index, id)| {
                        let outcome = panel.as_ref().and_then(|it| it.read(cx).outcome(id));
                        let (icon, color) = outcome_icon(outcome, cx);
                        row(index, format!("Teste {}", id.method), cx)
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                match event.click_count() {
                                    ..2 => this.select_in_balloon(index, cx),
                                    _ => this.open_from_balloon(index, window, cx),
                                }
                            }))
                            .child(Icon::new(icon).size(ui(14.)).text_color(color))
                            .child(div().flex_1().min_w_0().truncate().child(id.method.clone()))
                            .child(div().text_color(muted).child(id.class_name().to_owned()))
                            .into_any_element()
                    })
                    .collect()
            }
            Contents::Commits { commits, .. } => {
                let now = Timestamp::now();
                commits
                    .iter()
                    .enumerate()
                    .map(|(index, commit)| {
                        row(index, format!("Commit de {}: {}", commit.author, commit.subject), cx)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_from_balloon(index, window, cx);
                            }))
                            .child(
                                div()
                                    .flex_none()
                                    .font_family(mono.clone())
                                    .text_color(cx.theme().primary)
                                    .child(commit.short_hash().to_owned()),
                            )
                            .child(
                                div().flex_1().min_w_0().truncate().child(commit.subject.clone()),
                            )
                            .child(div().flex_none().text_color(muted).child(format!(
                                "{}, {}",
                                commit.author,
                                ago(commit.time, now)
                            )))
                            .into_any_element()
                    })
                    .collect()
            }
        }
    }
}
