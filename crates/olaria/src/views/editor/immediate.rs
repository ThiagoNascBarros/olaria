//! "Imediata": evaluates what is typed where the program stopped.

use std::collections::HashMap;

use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, ScrollHandle, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Sizable as _, h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::variables::VariableTree;
use crate::{
    integrations::debugger::{Debugger, Tree},
    theme::ui,
};

pub(super) struct Immediate {
    debugger: Entity<Debugger>,
    input: Entity<InputState>,
    /// The results that have something inside.
    trees: HashMap<usize, Entity<VariableTree>>,
    /// How far back ↑ went; `None` while typing something new.
    recalled: Option<usize>,
    /// What was being typed before ↑.
    draft: String,
    scroll: ScrollHandle,
    _subscriptions: [Subscription; 2],
}

impl Immediate {
    pub(super) fn new(
        debugger: Entity<Debugger>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Digite uma expressão"));
        let subscriptions = [
            cx.observe(&debugger, |this, _, cx| this.follow(cx)),
            cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let text = input.read(cx).value();
                    this.recalled = None;
                    this.debugger.update(cx, |debugger, cx| debugger.run_immediate(&text, cx));
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            }),
        ];
        let mut this = Self {
            debugger,
            input,
            trees: HashMap::new(),
            recalled: None,
            draft: String::new(),
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.follow(cx);
        this
    }

    /// One tree for each result, from the first time it is seen.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let lines = self.debugger.read(cx).immediate();
        let with_tree: Vec<_> = lines
            .iter()
            .filter(|line| line.result.as_ref().is_some_and(|result| !result.is_error()))
            .map(|line| line.id)
            .collect();
        self.trees.retain(|id, _| with_tree.contains(id));
        for id in with_tree {
            let debugger = self.debugger.clone();
            self.trees.entry(id).or_insert_with(|| {
                cx.new(|cx| VariableTree::new(Tree::Immediate(id), debugger, cx))
            });
        }
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// ↑ and ↓ go over what was typed before; Ctrl+L clears.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "l" && event.keystroke.modifiers.control {
            cx.stop_propagation();
            self.recalled = None;
            return self.debugger.update(cx, |debugger, cx| debugger.clear_immediate(cx));
        }
        let mut typed: Vec<String> = Vec::new();
        for line in self.debugger.read(cx).immediate() {
            if typed.last() != Some(&line.text) {
                typed.push(line.text.clone());
            }
        }
        let next = match (key, self.recalled) {
            ("up", None) => {
                self.draft = self.input.read(cx).value().to_string();
                typed.len().checked_sub(1)
            }
            ("up", Some(at)) => Some(at.saturating_sub(1)),
            ("down", Some(at)) => Some(at + 1).filter(|at| *at < typed.len()),
            _ => return,
        };
        cx.stop_propagation();
        self.recalled = next;
        let text = next.and_then(|at| typed.get(at).cloned()).unwrap_or_else(|| self.draft.clone());
        self.input.update(cx, |input, cx| input.set_value(text, window, cx));
    }
}

impl Focusable for Immediate {
    fn focus_handle(&self, cx: &gpui_kit::App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for Immediate {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mono = cx.theme().mono_font_family.clone();
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let lines = self.debugger.read(cx).immediate().to_vec();
        let is_empty = lines.is_empty();
        let lines = lines.into_iter().map(|line| {
            let failed = line.result.filter(|result| result.is_error());
            v_flex()
                .flex_none()
                .child(div().px_2().text_color(muted).child(format!("> {}", line.text)))
                .children(self.trees.get(&line.id).cloned())
                .children(failed.map(|result| {
                    div()
                        .id(("immediate-error", line.id))
                        .aria_label(result.value.clone())
                        .test_support()
                        .px_2()
                        .text_color(danger)
                        .child(result.value)
                }))
        });
        v_flex()
            .size_full()
            .font_family(mono)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .id("immediate-lines")
                            .size_full()
                            .py_1()
                            .gap_1()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .when(is_empty, |list| {
                                let help = "Digite uma expressão, uma chamada de método ou \
                                            nome = valor. O resultado aparece aqui.";
                                list.child(div().px_2().text_color(muted).child(help))
                            })
                            .children(lines),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
            .child(
                h_flex()
                    .flex_none()
                    .px_2()
                    .h(ui(32.))
                    .gap_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .capture_key_down(cx.listener(Self::on_key))
                    .child(div().text_color(muted).child(">"))
                    .child(
                        Input::new(&self.input)
                            .id("immediate-expression")
                            .small()
                            .bordered(false)
                            .aria_label("Expressão da Imediata"),
                    ),
            )
    }
}
