//! "Saída" (Output) panel: what `dotnet`, the debugger, Git and the C# server wrote, each source
//! on its own, as in Visual Studio's "Mostrar saída de:".

use std::{collections::HashMap, path::PathBuf};

use gpui_kit::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
    component::{
        ActiveTheme as _, Icon, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::dotnet::msbuild::parse_diagnostic;

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

/// shortcut: keeps the last 5,000 lines of each source; switch to a virtual list once there is a
/// need.
const MAX_LINES: usize = 5_000;

/// Who wrote a line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum OutputSource {
    #[default]
    Build,
    Tests,
    Debug,
    HotReload,
    Git,
    Packages,
    Language,
    Containers,
    General,
}

impl OutputSource {
    pub const ALL: [Self; 9] = [
        Self::Build,
        Self::Tests,
        Self::Debug,
        Self::HotReload,
        Self::Git,
        Self::Packages,
        Self::Language,
        Self::Containers,
        Self::General,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Build => "Compilação",
            Self::Tests => "Testes",
            Self::Debug => "Depurar",
            Self::HotReload => "Recarga Dinâmica",
            Self::Git => "Controle do Código-Fonte - Git",
            Self::Packages => "Gerenciador de Pacotes",
            Self::Language => "Servidor de Linguagem C#",
            Self::Containers => "Ferramentas de Contêiner",
            Self::General => "Geral",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputEvent {
    /// A line with an error was double-clicked: the file and its 0-based line and column.
    Open(PathBuf, (u32, u32)),
}

pub struct OutputPanel {
    lines: HashMap<OutputSource, Vec<SharedString>>,
    shown: OutputSource,
    wrap: bool,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<PanelEvent> for OutputPanel {}
impl EventEmitter<OutputEvent> for OutputPanel {}

impl OutputPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            lines: HashMap::new(),
            shown: OutputSource::Build,
            wrap: false,
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    /// Empties one source, as a new build does with "Compilação".
    pub fn clear_source(&mut self, source: OutputSource, cx: &mut Context<Self>) {
        self.lines.remove(&source);
        cx.notify();
    }

    /// "Limpar tudo": what is shown.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.clear_source(self.shown, cx);
    }

    pub fn push(
        &mut self,
        source: OutputSource,
        line: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let lines = self.lines.entry(source).or_default();
        lines.push(line.into());
        let excess = lines.len().saturating_sub(MAX_LINES);
        lines.drain(..excess);
        if source == self.shown {
            self.scroll.scroll_to_bottom();
            cx.notify();
        }
    }

    /// Changes "Mostrar saída de:".
    pub fn show(&mut self, source: OutputSource, cx: &mut Context<Self>) {
        if self.shown != source {
            self.shown = source;
            self.scroll.scroll_to_bottom();
            cx.notify();
        }
    }

    pub fn shown(&self) -> OutputSource {
        self.shown
    }

    pub fn wraps(&self) -> bool {
        self.wrap
    }

    pub fn toggle_wrap(&mut self, cx: &mut Context<Self>) {
        self.wrap = !self.wrap;
        cx.notify();
    }

    /// Every line of every source, for tests and diagnostics.
    pub fn text(&self) -> String {
        let all = OutputSource::ALL.iter().filter_map(|source| self.lines.get(source));
        all.flatten().map(SharedString::as_ref).collect::<Vec<_>>().join("\n")
    }

    /// The lines of one source, for tests.
    pub fn text_of(&self, source: OutputSource) -> String {
        let lines = self.lines.get(&source).into_iter().flatten();
        lines.map(SharedString::as_ref).collect::<Vec<_>>().join("\n")
    }

    /// Double-click on a line: opens the file of the error on it.
    pub fn open_line(&mut self, index: usize, cx: &mut Context<Self>) {
        let line = self.lines.get(&self.shown).and_then(|lines| lines.get(index));
        let Some(problem) = line.and_then(|line| parse_diagnostic(line)) else { return };
        cx.emit(OutputEvent::Open(problem.path, problem.position));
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
}

impl Focusable for OutputPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl OutputPanel {
    /// The bar of the window, as in Visual Studio: "Mostrar saída de:", "Limpar tudo" and line
    /// wrapping.
    fn render_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let shown = self.shown;
        let sources = Button::new("output-source")
            .outline()
            .xsmall()
            .w(ui(220.))
            .justify_between()
            .label(shown.label())
            .accessibility_label("Mostrar saída de")
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for source in OutputSource::ALL {
                    let this = this.clone();
                    let item = PopupMenuItem::new(source.label()).checked(source == shown);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| this.show(source, cx));
                    }));
                }
                menu
            });
        h_flex()
            .flex_none()
            .w_full()
            .px_2()
            .py_1()
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div().text_xs().text_color(cx.theme().muted_foreground).child("Mostrar saída de:"),
            )
            .child(sources)
            .child(
                Button::new("clear")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AppIcon::Delete))
                    .tooltip("Limpar tudo")
                    .accessibility_label("Limpar tudo")
                    .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
            )
            .child(
                Button::new("wrap")
                    .ghost()
                    .xsmall()
                    .selected(self.wrap)
                    .icon(Icon::new(AppIcon::TextWrap))
                    .tooltip("Quebra automática de linha")
                    .accessibility_label("Quebra automática de linha na Saída")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_wrap(cx))),
            )
            .into_any_element()
    }
}

impl Render for OutputPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wrap = self.wrap;
        let bar = self.render_bar(cx);
        let (hover, background) = (cx.theme().accent, editor_background(cx));
        let lines = self.lines.get(&self.shown).cloned().unwrap_or_default();
        let rows: Vec<_> = lines
            .into_iter()
            .enumerate()
            .map(|(index, line)| {
                div()
                    .id(("output-line", index))
                    .flex_none()
                    .min_h(ui(16.))
                    .when(!wrap, |row| row.whitespace_nowrap())
                    .when(wrap, |row| row.w_full())
                    .hover(move |row| row.bg(hover))
                    .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, _, cx| {
                        if event.click_count() == 2 {
                            this.open_line(index, cx);
                        }
                    }))
                    .child(line)
            })
            .collect();
        v_flex().size_full().bg(background).track_focus(&self.focus_handle).child(bar).child(
            div()
                .flex_1()
                .min_h_0()
                .relative()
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
                        .children(rows),
                )
                .vertical_scrollbar(&self.scroll),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_source_has_a_name() {
        let labels: Vec<_> = OutputSource::ALL.iter().map(|source| source.label()).collect();
        assert_eq!(labels.len(), 9);
        assert_eq!(labels[0], "Compilação");
    }
}
