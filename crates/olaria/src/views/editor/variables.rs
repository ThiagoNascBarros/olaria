//! A tree of variables, as in "Locais", a DataTip or a line of "Imediata": expanding, changing a
//! value and opening a text or a collection in its own tab.

use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::debug::eval::Variable;

use crate::{
    assets::AppIcon,
    integrations::debugger::{Debugger, Tree, VariableRow},
    theme::ui,
};

/// A value being changed.
struct Editing {
    key: String,
    variable: Variable,
    input: Entity<InputState>,
    /// Why the last try was refused.
    error: Option<SharedString>,
    _subscription: Subscription,
}

pub struct VariableTree {
    tree: Tree,
    debugger: Entity<Debugger>,
    editing: Option<Editing>,
    _subscription: Subscription,
}

impl VariableTree {
    pub fn new(tree: Tree, debugger: Entity<Debugger>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&debugger, |_, _, cx| cx.notify());
        Self { tree, debugger, editing: None, _subscription: subscription }
    }

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    /// In a balloon there are no columns to align with a header.
    fn is_compact(&self) -> bool {
        matches!(self.tree, Tree::Tip | Tree::Pin(_) | Tree::Immediate(_))
    }

    /// Says where a row is, for the ones who do not see the screen.
    fn label(&self, path: &str) -> String {
        match self.tree {
            Tree::Autos | Tree::Locals | Tree::Watch => path.to_owned(),
            Tree::Tip => format!("Dica {path}"),
            Tree::Pin(_) => format!("Fixado {path}"),
            Tree::Immediate(_) => format!("Imediata {path}"),
        }
    }

    fn edit(&mut self, row: &VariableRow, window: &mut Window, cx: &mut Context<Self>) {
        let is_known = !row.variable.value.is_empty() && row.variable.expression.is_some();
        if !is_known || self.debugger.read(cx).stopped().is_none() {
            return;
        }
        let value = row.variable.value.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.apply(window, cx),
                InputEvent::Blur => {
                    this.editing = None;
                    cx.notify();
                }
                _ => {}
            },
        );
        input.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
        self.editing = Some(Editing {
            key: row.key.clone(),
            variable: row.variable.clone(),
            input,
            error: None,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else { return };
        let (value, variable) = (editing.input.read(cx).value(), editing.variable.clone());
        let setting =
            self.debugger.update(cx, |debugger, cx| debugger.set_value(&variable, &value, cx));
        cx.spawn_in(window, async move |this, cx| {
            let result = setting.await;
            this.update(cx, |this, cx| {
                match (result, &mut this.editing) {
                    (Err(error), Some(editing)) => editing.error = Some(error.into()),
                    _ => this.editing = None,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" && self.editing.take().is_some() {
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn render_value(&self, index: usize, row: &VariableRow, cx: &mut Context<Self>) -> AnyElement {
        if let Some(editing) = self.editing.as_ref().filter(|editing| editing.key == row.key) {
            return h_flex()
                .flex_1()
                .min_w(ui(120.))
                .gap_2()
                .capture_key_down(cx.listener(Self::on_key))
                .child(
                    Input::new(&editing.input)
                        .id("variable-value")
                        .xsmall()
                        .aria_label(format!("Novo valor de {}", row.path)),
                )
                .children(editing.error.clone().map(|error| {
                    div()
                        .id("variable-error")
                        .aria_label(error.clone())
                        .test_support()
                        .flex_none()
                        .text_color(cx.theme().danger)
                        .child(error)
                }))
                .into_any_element();
        }
        let is_red = row.changed || row.variable.is_error();
        let editable = row.clone();
        div()
            .id(("value", index))
            .aria_label(format!("{}: {}", self.label(&row.path), row.variable.value))
            .test_support()
            .flex_1()
            .min_w_0()
            .truncate()
            .font_family(cx.theme().mono_font_family.clone())
            .when(is_red, |value| value.text_color(cx.theme().danger))
            .child(row.variable.value.replace('\n', " "))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    this.edit(&editable, window, cx);
                }
            }))
            .into_any_element()
    }

    fn render_row(&self, index: usize, row: VariableRow, cx: &mut Context<Self>) -> AnyElement {
        let is_compact = self.is_compact();
        let value = self.render_value(index, &row, cx);
        let label = self.label(&row.path);
        let VariableRow { variable, depth, key, expanded, .. } = row;
        let chevron = Button::new(("expand", index))
            .ghost()
            .xsmall()
            .icon(if expanded { IconName::ChevronDown } else { IconName::ChevronRight })
            .accessibility_label(match expanded {
                true => format!("Recolher {label}"),
                false => format!("Expandir {label}"),
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.debugger.update(cx, |debugger, cx| debugger.toggle_variable(&key, cx));
            }));
        let has_view = variable.is_string() || variable.is_collection();
        let view = has_view.then(|| {
            let variable = variable.clone();
            Button::new(("visualize", index))
                .ghost()
                .xsmall()
                .icon(Icon::new(AppIcon::Search).size(ui(12.)))
                .tooltip("Abrir no visualizador")
                .accessibility_label(format!("Visualizar {label}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.debugger.update(cx, |debugger, cx| debugger.visualize(&variable, cx));
                }))
        });
        let removable = self.tree == Tree::Watch && depth == 0;
        h_flex()
            .flex_none()
            .h(ui(24.))
            .px_2()
            .gap_2()
            .when(!is_compact, |line| {
                line.border_b_1().border_color(cx.theme().border.opacity(0.4))
            })
            .child(
                h_flex()
                    .map(|name| match is_compact {
                        true => name.min_w(ui(90.)),
                        false => name.w(ui(260.)),
                    })
                    .flex_none()
                    .pl(ui(16. * depth as f32))
                    .child(
                        div()
                            .w(ui(22.))
                            .flex_none()
                            .when(variable.reference != 0, |slot| slot.child(chevron)),
                    )
                    .child(div().truncate().child(variable.name.clone())),
            )
            .child(value)
            .child(div().w(ui(22.)).flex_none().children(view))
            .when(!is_compact, |line| {
                line.child(
                    div()
                        .w(ui(220.))
                        .flex_none()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(variable.kind),
                )
            })
            .when(removable, |line| {
                let expression = variable.name.clone();
                line.child(
                    Button::new(("remove", index))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                        .accessibility_label(format!("Remover {expression}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.debugger.update(cx, |debugger, cx| {
                                debugger.remove_watch(&expression, cx);
                            });
                        })),
                )
            })
            .into_any_element()
    }
}

/// The names of the columns, over the panels.
pub(super) fn variables_header(cx: &App) -> impl IntoElement + use<> {
    h_flex()
        .flex_none()
        .h(ui(24.))
        .px_2()
        .gap_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .text_color(cx.theme().muted_foreground)
        .child(div().w(ui(260.)).pl(ui(22.)).flex_none().child("Nome"))
        .child(div().flex_1().child("Valor"))
        .child(div().w(ui(22.)).flex_none())
        .child(div().w(ui(220.)).flex_none().child("Tipo"))
}

impl Render for VariableTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.debugger.read(cx).rows(self.tree);
        let rows: Vec<_> = rows
            .into_iter()
            .enumerate()
            .map(|(index, row)| self.render_row(index, row, cx))
            .collect();
        v_flex().w_full().children(rows)
    }
}
