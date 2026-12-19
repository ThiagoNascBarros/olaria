//! "Saída" (Output) panel: what `dotnet` wrote.

use gpui_kit::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
};

use crate::{assets::AppIcon, theme::editor_background};

/// shortcut: keeps the last 5,000 lines; switch to a virtual list once there is a build.
const MAX_LINES: usize = 5_000;

pub struct OutputPanel {
    lines: Vec<SharedString>,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<PanelEvent> for OutputPanel {}

impl OutputPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self { lines: Vec::new(), scroll: ScrollHandle::new(), focus_handle: cx.focus_handle() }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.lines.clear();
        cx.notify();
    }

    pub fn push(&mut self, line: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.lines.push(line.into());
        let excess = self.lines.len().saturating_sub(MAX_LINES);
        self.lines.drain(..excess);
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// Every line, for tests and diagnostics.
    pub fn text(&self) -> String {
        self.lines.iter().map(SharedString::as_ref).collect::<Vec<_>>().join("\n")
    }
}

impl BasePanel for OutputPanel {
    fn panel_name(&self) -> &'static str {
        "output"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for OutputPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Saída"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }

    fn toolbar_buttons(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<Vec<Button>> {
        Some(vec![
            Button::new("clear")
                .ghost()
                .xsmall()
                .icon(Icon::new(AppIcon::Delete))
                .tooltip("Limpar")
                .accessibility_label("Limpar a saída")
                .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
        ])
    }
}

impl Focusable for OutputPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for OutputPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(
                v_flex()
                    .id("output-lines")
                    .size_full()
                    .px_3()
                    .py_2()
                    .overflow_scroll()
                    .track_scroll(&self.scroll)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_xs()
                    .children(
                        self.lines
                            .iter()
                            .map(|line| div().flex_none().whitespace_nowrap().child(line.clone())),
                    ),
            )
            .vertical_scrollbar(&self.scroll)
    }
}
