//! The list next to the cursor of "Inserir trecho", "Envolver com" and the clipboard history
//! (OLARIA-036), like Visual Studio's: type to filter, arrows to choose, Enter to insert.

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::support::fuzzy;

use crate::{
    assets::AppIcon,
    theme::{accents, code_size, ui},
};

/// Rows shown at once; the rest scroll.
const VISIBLE: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnippetListEvent {
    /// The item at this index of the list given to [`SnippetList::new`].
    Pick(usize),
    Dismiss,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    pub label: SharedString,
    /// The shortcut of a snippet, on the right.
    pub detail: SharedString,
    /// Shown under the label: a snippet's description or the lines of a copy.
    pub note: SharedString,
}

pub struct SnippetList {
    title: SharedString,
    items: Vec<ListItem>,
    /// Indexes of `items` that match what was typed.
    shown: Vec<usize>,
    selected: usize,
    /// The clipboard history shows code, in the editor's font.
    code: bool,
    icon: AppIcon,
    query: Entity<InputState>,
    _subscription: Subscription,
}

impl EventEmitter<SnippetListEvent> for SnippetList {}

impl SnippetList {
    pub fn new(
        title: impl Into<SharedString>,
        icon: AppIcon,
        items: Vec<ListItem>,
        code: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Digite para filtrar"));
        query.update(cx, |query, cx| query.focus(window, cx));
        let subscription = cx.subscribe(&query, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => this.filter(cx),
            InputEvent::PressEnter { .. } => this.confirm(this.selected, cx),
            InputEvent::Focus | InputEvent::Blur => {}
        });
        let shown = (0..items.len()).collect();
        Self {
            title: title.into(),
            items,
            shown,
            selected: 0,
            code,
            icon,
            query,
            _subscription: subscription,
        }
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value();
        let text = text.trim();
        self.shown = if text.is_empty() {
            (0..self.items.len()).collect()
        } else {
            let indexed: Vec<(usize, String)> = self
                .items
                .iter()
                .enumerate()
                .map(|(index, item)| (index, format!("{} {}", item.label, item.detail)))
                .collect();
            fuzzy::rank(text, &indexed, |(_, text)| text.as_str(), usize::MAX)
                .into_iter()
                .map(|(index, _)| *index)
                .collect()
        };
        self.selected = 0;
        cx.notify();
    }

    fn confirm(&mut self, row: usize, cx: &mut Context<Self>) {
        if let Some(index) = self.shown.get(row) {
            cx.emit(SnippetListEvent::Pick(*index));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let last = self.shown.len().saturating_sub(1);
        match event.keystroke.key.as_str() {
            "down" => self.selected = if self.selected >= last { 0 } else { self.selected + 1 },
            "up" => self.selected = self.selected.checked_sub(1).unwrap_or(last),
            "tab" => return self.confirm(self.selected, cx),
            "escape" => cx.emit(SnippetListEvent::Dismiss),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for SnippetList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let teal = accents(cx).teal;
        let muted = cx.theme().muted_foreground;
        let first = self.selected.saturating_sub(VISIBLE - 1);
        let rows = self.shown.iter().enumerate().skip(first).take(VISIBLE).map(|(row, index)| {
            let item = &self.items[*index];
            div()
                .id(("snippet-item", row))
                .aria_label(item.label.clone())
                .test_support()
                .w_full()
                .px_2()
                .py_1()
                .cursor_pointer()
                .when(row == self.selected, |row| row.bg(cx.theme().accent))
                .hover(|style| style.bg(cx.theme().accent))
                .on_click(cx.listener(move |this, _, _, cx| this.confirm(row, cx)))
                .child(
                    h_flex()
                        .gap_2()
                        .child(Icon::new(self.icon).small().text_color(teal))
                        .child(div().flex_1().min_w_0().truncate().child(item.label.clone()))
                        .child(div().text_color(muted).child(item.detail.clone())),
                )
                .when(!item.note.is_empty(), |row| {
                    row.child(
                        div()
                            .pl(ui(22.))
                            .text_color(muted)
                            .when(self.code, |note| {
                                note.font_family(cx.theme().mono_font_family.clone())
                            })
                            .map(|note| match self.code {
                                true => note.text_size(code_size(cx) * 0.85),
                                false => note.text_size(ui(11.)),
                            })
                            .whitespace_normal()
                            .child(item.note.clone()),
                    )
                })
        });
        v_flex()
            .id("snippet-list")
            .aria_label(self.title.clone())
            .test_support()
            .w(ui(360.))
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .shadow_md()
            .overflow_hidden()
            .text_size(ui(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_key_down(cx.listener(Self::on_key))
            .child(div().px_2().pt_1().text_color(muted).child(self.title.clone()))
            .child(
                div().p_1().child(
                    Input::new(&self.query)
                        .id("snippet-list-query")
                        .aria_label("Filtrar a lista")
                        .small(),
                ),
            )
            .children(rows)
            .when(self.shown.is_empty(), |list| {
                list.child(div().px_2().py_1().text_color(muted).child("Nenhum item."))
            })
            .child(div().h(px(4.)))
    }
}
