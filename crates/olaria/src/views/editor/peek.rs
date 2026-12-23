//! "Espiar Definição" (OLARIA-042): the code of a definition between the lines of another tab.
//!
//! The editor leaves blank rows below the line, and [`PeekView`] is drawn over them. Inside it
//! there is a whole [`DocumentPanel`], so every command of a tab works there too. Its text follows
//! the file's tab; a closed file opens in a tab behind on the first edit, so there is always a tab
//! that shows what is left to save.

use std::{cell::Cell, ops::Range, path::PathBuf, rc::Rc};

use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render,
    ScrollHandle, StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    WeakEntity, Window, canvas,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Spacer, SpacerProvider},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div, point,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::{
    config::settings::{EditorOptions, EditorVisuals, ScrollbarMode},
    debug::breakpoint::Breakpoint,
    editing::{document::Document, editorconfig::EditorStyle},
};

use super::{
    BreakpointSettings, BreakpointSettingsEvent, DocumentEvent, DocumentPanel, breakpoint_settings,
    mirror,
};
use crate::{
    actions::{ClosePeek, PromotePreview},
    assets::AppIcon,
    integrations::debugger::Debugger,
    theme::{editor_background, ui, ui_px},
};

/// Height of a peek, in lines of the code around it.
const ROWS: usize = 12;
/// Width left for the scrollbar of the code around.
const SCROLLBAR: f32 = 16.;
/// How many peeks one inside the other the trail keeps.
const TRAIL: usize = 5;

/// One definition to show.
pub struct PeekSource {
    pub document: Document,
    pub text: String,
    pub style: EditorStyle,
    /// Line and column, starting at 0.
    pub position: (u32, u32),
    /// The text of the line, for the list.
    pub preview: String,
    /// The tab of the file, when it is open.
    pub open: Option<Entity<DocumentPanel>>,
}

impl PeekSource {
    fn name(&self) -> String {
        let path = self.document.path();
        path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
    }

    fn line(&self) -> u32 {
        self.position.0 + 1
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeekEvent {
    Close,
    /// Something for the tab around to pass on, as if it had happened in it.
    Forward(DocumentEvent),
}

/// What one dot of the trail shows.
struct Step {
    sources: Vec<PeekSource>,
    selected: usize,
    panel: Entity<DocumentPanel>,
    /// The tab the text follows.
    tab: Option<WeakEntity<DocumentPanel>>,
    /// Links the two texts.
    _links: Option<[Subscription; 2]>,
    _events: Subscription,
}

pub struct PeekView {
    steps: Vec<Step>,
    current: usize,
    visuals: EditorVisuals,
    /// Of the code around, which has the same size.
    line_height: Pixels,
    list_focus: FocusHandle,
    list_scroll: ScrollHandle,
}

impl EventEmitter<PeekEvent> for PeekView {}

impl PeekView {
    fn new(visuals: &EditorVisuals, line_height: Pixels, cx: &mut Context<Self>) -> Self {
        let mut visuals = visuals.clone();
        // There is no room for them in a few lines.
        visuals.sticky_scroll = false;
        visuals.scrollbar.mode = ScrollbarMode::Bar;
        Self {
            steps: Vec::new(),
            current: 0,
            visuals,
            line_height,
            list_focus: cx.focus_handle(),
            list_scroll: ScrollHandle::new(),
        }
    }

    fn step(&self) -> Option<&Step> {
        self.steps.get(self.current)
    }

    fn source(&self) -> Option<&PeekSource> {
        self.step().and_then(|step| step.sources.get(step.selected))
    }

    /// The code being shown.
    pub fn panel(&self) -> Option<&Entity<DocumentPanel>> {
        self.step().map(|step| &step.panel)
    }

    /// The tab of the file being shown, if it has one.
    pub fn tab(&self) -> Option<Entity<DocumentPanel>> {
        self.step()?.tab.as_ref()?.upgrade()
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.list_focus.is_focused(window)
            || self.panel().is_some_and(|panel| panel.focus_handle(cx).is_focused(window))
    }

    /// Shows these definitions after the current ones in the trail.
    fn push(&mut self, sources: Vec<PeekSource>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.make_step(sources, 0, window, cx) else { return };
        self.steps.truncate(self.current + 1);
        self.steps.push(step);
        if self.steps.len() > TRAIL {
            self.steps.remove(0);
        }
        self.current = self.steps.len() - 1;
        self.focus(window, cx);
        cx.notify();
    }

    fn make_step(
        &mut self,
        sources: Vec<PeekSource>,
        selected: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Step> {
        let source = sources.get(selected)?;
        let open = source.open.as_ref();
        let text = open.map_or(source.text.clone(), |open| open.read(cx).text(cx).into());
        let options = EditorOptions { all: self.visuals.clone(), ..EditorOptions::default() };
        let panel = cx.new(|cx| {
            let (document, style) = (source.document.clone(), source.style.clone());
            DocumentPanel::new(document, text, style, &options, window, cx)
        });
        let (position, line_height) = (source.position, self.line_height);
        panel.update(cx, |panel, cx| {
            panel.go_to(position, window, cx);
            let top = point(px(0.), -line_height * position.0 as f32);
            panel.editor().update(cx, |editor, cx| editor.set_scroll_offset(top, cx));
        });
        let links = open.map(|open| {
            let tab = open.read(cx).editor().clone();
            let peeked = panel.read(cx).editor().clone();
            mirror::link(&tab, &peeked, window, cx)
        });
        let tab = open.map(Entity::downgrade);
        let events = cx.subscribe(&panel, Self::on_panel_event);
        cx.emit(PeekEvent::Forward(DocumentEvent::PeekShown(panel.clone())));
        Some(Step { selected, panel, tab, _links: links, _events: events, sources })
    }

    fn on_panel_event(
        &mut self,
        panel: Entity<DocumentPanel>,
        event: &DocumentEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            DocumentEvent::Edited if self.panel() == Some(&panel) && self.tab().is_none() => {
                cx.emit(PeekEvent::Forward(DocumentEvent::PeekEdited));
            }
            DocumentEvent::Activated
            | DocumentEvent::Open(..)
            | DocumentEvent::Refactor(_)
            | DocumentEvent::Zoom(_)
            | DocumentEvent::FindElsewhere(_)
            | DocumentEvent::ReplaceInFiles { .. }
            | DocumentEvent::HoldHints(_) => cx.emit(PeekEvent::Forward(event.clone())),
            _ => {}
        }
    }

    /// The file has a tab now, which gets what was typed here. With changes of its own to save,
    /// the tab wins.
    pub fn follow(
        &mut self,
        tab: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(step) = self.steps.get_mut(self.current) else { return };
        let (mine, theirs) = (step.panel.read(cx).text(cx), tab.read(cx).text(cx));
        if mine != theirs {
            let (target, text) = match tab.read(cx).is_dirty() {
                true => (&step.panel, theirs),
                false => (tab, mine),
            };
            target.update(cx, |panel, cx| panel.restore_unsaved(text.into(), window, cx));
        }
        let editors = (tab.read(cx).editor().clone(), step.panel.read(cx).editor().clone());
        step.tab = Some(tab.downgrade());
        step._links = Some(mirror::link(&editors.0, &editors.1, window, cx));
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.current;
        let Some(step) = self.steps.get_mut(current) else { return };
        if index >= step.sources.len() || index == step.selected {
            return;
        }
        // An edit may have opened the file since.
        if step.sources[step.selected].open.is_none() {
            step.sources[step.selected].open = step.tab.as_ref().and_then(WeakEntity::upgrade);
        }
        let sources = std::mem::take(&mut step.sources);
        if let Some(step) = self.make_step(sources, index, window, cx) {
            // The list also has a row for each file.
            let files =
                step.sources[..=index].chunk_by(|a, b| a.document.path() == b.document.path());
            self.list_scroll.scroll_to_item(index + files.count());
            self.steps[current] = step;
            // Placing the cursor in the new editor also gives it the focus.
            self.list_focus.focus(window, cx);
        }
        cx.notify();
    }

    fn go_back_to(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.current = step.min(self.steps.len().saturating_sub(1));
        self.focus(window, cx);
        cx.notify();
    }

    /// The list, when there is something to choose; otherwise the code.
    fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.step() else { return };
        match step.sources.len() > 1 {
            true => self.list_focus.focus(window, cx),
            false => step.panel.update(cx, |panel, cx| panel.focus(window, cx)),
        }
    }

    fn promote(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.panel() else { return };
        let panel = panel.read(cx);
        let (line, column) = panel.cursor(cx);
        let place = (panel.document().path().to_path_buf(), (line - 1, column - 1));
        cx.emit(PeekEvent::Forward(DocumentEvent::PeekPromoted(place.0, place.1)));
        cx.emit(PeekEvent::Close);
    }

    fn on_list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.step() else { return };
        let (selected, panel) = (step.selected, step.panel.clone());
        match event.keystroke.key.as_str() {
            "up" => self.select(selected.saturating_sub(1), window, cx),
            "down" => self.select(selected + 1, window, cx),
            "enter" => panel.update(cx, |panel, cx| panel.focus(window, cx)),
            "escape" => cx.emit(PeekEvent::Close),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn render_header(&self, source: &PeekSource, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = cx.theme().primary;
        let dots = (self.steps.len() > 1).then(|| {
            let dots = self.steps.iter().enumerate().map(|(index, step)| {
                let current = index == self.current;
                let name = step.sources.get(step.selected).map(PeekSource::name);
                div()
                    .id(("peek-step", index))
                    .aria_label(format!(
                        "Voltar à espiada {}: {}",
                        index + 1,
                        name.unwrap_or_default()
                    ))
                    .test_support()
                    .cursor_pointer()
                    .p_0p5()
                    .child(
                        div()
                            .size(ui(9.))
                            .rounded_full()
                            .border_1()
                            .border_color(accent)
                            .when(current, |dot| dot.bg(accent)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go_back_to(index, window, cx);
                    }))
            });
            h_flex().flex_none().gap_0p5().children(dots)
        });
        let tool = |id: &'static str, icon, label: &'static str, tooltip: &'static str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(tooltip)
                .accessibility_label(label)
        };
        h_flex()
            .flex_none()
            .h(ui(24.))
            .px_2()
            .gap_2()
            .bg(cx.theme().tokens.tab_bar)
            .border_b_1()
            .border_color(cx.theme().border)
            .children(dots)
            .child(div().flex_none().child(source.name()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("({})", source.line())),
            )
            .child(
                tool(
                    "peek-promote",
                    AppIcon::WindowNew,
                    "Promover para documento",
                    "Promover para documento (Ctrl+Alt+Home)",
                )
                .on_click(cx.listener(|this, _, _, cx| this.promote(cx))),
            )
            .child(
                tool("peek-close", AppIcon::Dismiss, "Fechar espiada", "Fechar (Esc)")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PeekEvent::Close))),
            )
    }

    fn render_list(&self, step: &Step, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut rows = Vec::new();
        let mut last: Option<PathBuf> = None;
        for (index, source) in step.sources.iter().enumerate() {
            let path = source.document.path();
            if last.as_deref() != Some(path) {
                rows.push(
                    div()
                        .flex_none()
                        .px_2()
                        .h(ui(22.))
                        .truncate()
                        .font_semibold()
                        .child(source.name())
                        .into_any_element(),
                );
                last = Some(path.to_path_buf());
            }
            let preview = source.preview.trim().to_owned();
            rows.push(
                div()
                    .id(("peek-source", index))
                    .aria_label(format!("{}, linha {}: {preview}", source.name(), source.line()))
                    .test_support()
                    .flex_none()
                    .pl_4()
                    .pr_2()
                    .h(ui(22.))
                    .truncate()
                    .cursor_pointer()
                    .when(index == step.selected, |row| row.bg(cx.theme().list_active))
                    .child(format!("{}: {preview}", source.line()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.list_focus.focus(window, cx);
                        this.select(index, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        div()
            .relative()
            .flex_none()
            .w(ui(260.))
            .h_full()
            .border_l_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .id("peek-list")
                    .track_focus(&self.list_focus)
                    .on_key_down(cx.listener(Self::on_list_key))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.list_scroll)
                    .children(rows),
            )
            .vertical_scrollbar(&self.list_scroll)
    }
}

impl Focusable for PeekView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.panel().map_or(self.list_focus.clone(), |panel| panel.focus_handle(cx))
    }
}

impl Render for PeekView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (Some(step), Some(source)) = (self.step(), self.source()) else {
            return div().into_any_element();
        };
        let label = format!("Espiar Definição: {}, linha {}", source.name(), source.line());
        let list = (step.sources.len() > 1).then(|| self.render_list(step, cx));
        v_flex()
            .id("peek")
            .key_context("Peek")
            .aria_label(label)
            .test_support()
            .size_full()
            // The mouse here is not over the code behind.
            .occlude()
            .bg(editor_background(cx))
            .border_y_1()
            .border_color(cx.theme().primary)
            .on_action(cx.listener(|this, _: &ClosePeek, _, cx| {
                let completing = this.panel().is_some_and(|panel| {
                    panel.read(cx).editor().read(cx).completion_menu_state().open
                });
                match completing {
                    // The list closes first.
                    true => cx.propagate(),
                    false => cx.emit(PeekEvent::Close),
                }
            }))
            .on_action(cx.listener(|this, _: &PromotePreview, _, cx| this.promote(cx)))
            .child(self.render_header(source, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(div().flex_1().min_w_0().h_full().child(step.panel.clone()))
                    .children(list),
            )
            .into_any_element()
    }
}

/// Top left of the element that holds the editor, in the window, as last drawn.
pub(super) type CodeTop = Rc<Cell<Option<Point<Pixels>>>>;

/// The peek of a tab and the line it is below, starting at 0.
pub(super) struct Peek {
    view: Entity<PeekView>,
    line: u32,
    _events: Subscription,
}

/// The rows without text: below the line of what is shown between the lines and above each member with CodeLens.
struct Room {
    /// The line and how many rows below it, for the peek and the settings of a breakpoint.
    inlays: Vec<(usize, usize)>,
    lenses: Vec<u32>,
}

impl SpacerProvider for Room {
    fn spacers(&self, lines: Range<usize>, _: &App) -> Vec<Spacer> {
        let inlays = self.inlays.iter().filter(|(line, _)| lines.contains(line));
        let lenses = self.lenses.iter().map(|line| *line as usize);
        let lenses = lenses.filter(|line| lines.contains(line)).map(|line| Spacer::above(line, 1));
        inlays.map(|(line, rows)| Spacer::below(*line, *rows)).chain(lenses).collect()
    }
}

impl DocumentPanel {
    /// The open peek of this tab.
    pub fn peek(&self) -> Option<&Entity<PeekView>> {
        self.peek.as_ref().map(|peek| &peek.view)
    }

    /// The code being peeked, when the peek is in use.
    pub fn peeked_code(&self, window: &Window, cx: &App) -> Option<Entity<DocumentPanel>> {
        let view = self.peek()?.read(cx);
        view.is_focused(window, cx).then(|| view.panel().cloned())?
    }

    /// The tab of the file being peeked, when the peek is in use.
    pub fn peeked_tab(&self, window: &Window, cx: &App) -> Option<Entity<DocumentPanel>> {
        let view = self.peek()?.read(cx);
        view.is_focused(window, cx).then(|| view.tab())?
    }

    /// Shows definitions below the cursor's line, or inside the peek if it is in use.
    /// The definitions may be in this same tab, so it cannot be updating.
    pub fn show_peek(
        this: &Entity<Self>,
        sources: Vec<PeekSource>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if sources.is_empty() {
            return;
        }
        let nested = this.read(cx).peek().cloned();
        let nested = nested.filter(|view| view.read(cx).is_focused(window, cx));
        let view = nested.or_else(|| this.update(cx, |this, cx| this.start_peek(window, cx)));
        if let Some(view) = view {
            view.update(cx, |view, cx| view.push(sources, window, cx));
        }
    }

    fn start_peek(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<PeekView>> {
        let line = self.cursor(cx).0 - 1;
        let line_height = self.editor.read(cx).line_height()?;
        self.close_change(window, cx);
        self.close_breakpoint_settings(window, cx);
        let visuals = self.visual_options().clone();
        let view = cx.new(|cx| PeekView::new(&visuals, line_height, cx));
        let events =
            cx.subscribe_in(&view, window, |this, _, event: &PeekEvent, window, cx| match event {
                PeekEvent::Close => this.close_peek(window, cx),
                PeekEvent::Forward(event) => cx.emit(event.clone()),
            });
        self.peek = Some(Peek { view: view.clone(), line, _events: events });
        self.make_room(cx);
        cx.notify();
        Some(view)
    }

    pub fn close_peek(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(peek) = self.peek.take() else { return };
        if peek.view.read(cx).is_focused(window, cx) {
            self.focus(window, cx);
        }
        self.make_room(cx);
        cx.notify();
    }

    pub(super) fn make_room(&self, cx: &mut Context<Self>) {
        let mut inlays: Vec<_> = self.peek.iter().map(|peek| (peek.line as usize, ROWS)).collect();
        inlays.extend(self.strip.iter().map(|strip| (strip.line, strip.rows)));
        inlays.extend(self.changes.peek.iter().map(|peek| (peek.line(), peek.rows)));
        let lenses = self.lens.lines();
        let room = (!inlays.is_empty() || !lenses.is_empty()).then_some(Room { inlays, lenses });
        self.editor.update(cx, |editor, cx| {
            editor.set_spacer_provider(room.map(|room| Rc::new(room) as Rc<_>), cx);
        });
    }

    /// Lines that came or went above the peek take it with them.
    pub(super) fn move_peek(
        &mut self,
        line: u32,
        removed: u32,
        added: u32,
        cx: &mut Context<Self>,
    ) {
        let Some(peek) = self.peek.as_mut().filter(|peek| line < peek.line) else { return };
        peek.line = (peek.line + added).saturating_sub(removed).max(line);
        self.make_room(cx);
    }

    /// Goes over the editor, in the element that holds it: the peek, on the rows left for it.
    pub(super) fn render_peek(&self, cx: &App) -> Div {
        let area = self.code_top.clone();
        let layer = div().absolute().top_0().left_0().size_full().overflow_hidden().child(
            canvas(move |bounds, _, _| area.set(Some(bounds.origin)), |_, _, _, _| {})
                .absolute()
                .size_full(),
        );
        let peek = self
            .peek
            .as_ref()
            .map(|peek| (peek.line as usize, ROWS, gpui_kit::AnyView::from(peek.view.clone())));
        let strip =
            self.strip.as_ref().map(|strip| (strip.line, strip.rows, strip.view.clone().into()));
        let place = |(line, rows, view): (usize, usize, gpui_kit::AnyView)| {
            let editor = self.editor.read(cx);
            let height = editor.line_height()?;
            let map = editor.display_map();
            let row = map.buffer_line_to_display_row(line)
                + map.visible_wrap_row_count_for_buffer_line(line);
            let padding = editor.input_bounds().top() - self.code_top.get()?.y;
            let top = padding + height * row as f32 + editor.scroll_offset().y;
            Some((top, height * rows as f32, view))
        };
        let change = self
            .changes
            .peek
            .as_ref()
            .map(|peek| (peek.line(), peek.rows, peek.view.clone().into()));
        let places = [peek, strip, change].into_iter().flatten().filter_map(place);
        layer.children(places.map(|(top, height, view)| {
            // Clear of the scrollbar.
            div().absolute().top(top).h(height).left_0().right(ui(SCROLLBAR)).child(view)
        }))
    }
}

/// The settings of a breakpoint, below its line.
pub(super) struct Strip {
    view: Entity<BreakpointSettings>,
    line: usize,
    rows: usize,
    _events: Subscription,
}

impl DocumentPanel {
    /// Shows the settings of a breakpoint below its line, in place of what was open there.
    pub fn show_breakpoint_settings(
        &mut self,
        debugger: &Entity<Debugger>,
        point: &Breakpoint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(line_height) = self.editor.read(cx).line_height() else { return };
        self.close_peek(window, cx);
        self.close_change(window, cx);
        let rows = (ui_px(breakpoint_settings::HEIGHT, cx) / line_height).ceil() as usize;
        let view = cx.new(|cx| BreakpointSettings::new(debugger.clone(), point, window, cx));
        let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            BreakpointSettingsEvent::Close => this.close_breakpoint_settings(window, cx),
            BreakpointSettingsEvent::Moved(line) => {
                if let Some(strip) = &mut this.strip {
                    strip.line = *line;
                    this.make_room(cx);
                    cx.notify();
                }
            }
        });
        self.strip = Some(Strip { view: view.clone(), line: point.line, rows, _events: events });
        self.make_room(cx);
        window.defer(cx, move |window, cx| {
            view.update(cx, |view, cx| view.focus_first(window, cx));
        });
        cx.notify();
    }

    pub fn close_breakpoint_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(strip) = self.strip.take() else { return };
        self.make_room(cx);
        if strip.view.focus_handle(cx).contains_focused(window, cx) || window.focused(cx).is_none()
        {
            self.focus(window, cx);
        }
        cx.notify();
    }
}
