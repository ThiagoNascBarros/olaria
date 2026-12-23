//! Panels shown while debugging: variables, watch, call stack and breakpoints.

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use super::{
    immediate::Immediate,
    variables::{VariableTree, variables_header},
};
use crate::{
    assets::AppIcon,
    integrations::debugger::{Debugger, Tree},
    theme::{accents, editor_background, ui},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugPanelKind {
    Autos,
    Locals,
    Watch,
    CallStack,
    Breakpoints,
    Immediate,
}

impl DebugPanelKind {
    pub const ALL: [Self; 6] = [
        Self::Autos,
        Self::Locals,
        Self::Watch,
        Self::CallStack,
        Self::Breakpoints,
        Self::Immediate,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Autos => "Automáticos",
            Self::Locals => "Locais",
            Self::Watch => "Inspeção",
            Self::CallStack => "Pilha de chamadas",
            Self::Breakpoints => "Pontos de interrupção",
            Self::Immediate => "Imediata",
        }
    }
}

/// Request to show the line of a breakpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenBreakpoint(pub std::path::PathBuf, pub usize);

pub struct DebugPanel {
    kind: DebugPanelKind,
    /// Opened by the user, it stays when the program ends.
    kept: bool,
    debugger: Entity<Debugger>,
    /// The variables, in the panels that show them.
    tree: Option<Entity<VariableTree>>,
    immediate: Option<Entity<Immediate>>,
    expression: Entity<InputState>,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<OpenBreakpoint> for DebugPanel {}
impl EventEmitter<PanelEvent> for DebugPanel {}

impl DebugPanel {
    pub fn new(
        kind: DebugPanelKind,
        kept: bool,
        debugger: Entity<Debugger>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let expression =
            cx.new(|cx| InputState::new(window, cx).placeholder("Adicionar expressão"));
        let subscriptions = [
            cx.observe(&debugger, |_, _, cx| cx.notify()),
            cx.subscribe_in(&expression, window, |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let text = input.read(cx).value().trim().to_owned();
                    this.debugger.update(cx, |debugger, cx| debugger.add_watch(text, cx));
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
            }),
        ];
        let tree = match kind {
            DebugPanelKind::Autos => Some(Tree::Autos),
            DebugPanelKind::Locals => Some(Tree::Locals),
            DebugPanelKind::Watch => Some(Tree::Watch),
            _ => None,
        };
        let tree = tree.map(|tree| cx.new(|cx| VariableTree::new(tree, debugger.clone(), cx)));
        let immediate = (kind == DebugPanelKind::Immediate)
            .then(|| cx.new(|cx| Immediate::new(debugger.clone(), window, cx)));
        Self {
            kind,
            kept,
            debugger,
            tree,
            immediate,
            expression,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn kind(&self) -> DebugPanelKind {
        self.kind
    }

    /// Whether it stays when the program ends.
    pub(super) fn is_kept(&self) -> bool {
        self.kept
    }

    fn render_stack(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(stopped) = self.debugger.read(cx).stopped() else { return Vec::new() };
        let (frames, current) = (stopped.frames.clone(), stopped.frame);
        let render = |(index, frame): (usize, crate::integrations::debugger::Frame)| {
            let place = frame.source.as_ref().map(|(path, line)| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("{name}, linha {}", line + 1)
            });
            Button::new(("frame", index))
                .ghost()
                .w_full()
                .h(ui(24.))
                .px_2()
                .rounded(px(0.))
                .accessibility_label(format!("Pilha: {}", frame.name))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.debugger.update(cx, |debugger, cx| debugger.select_frame(index, cx));
                }))
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(div().w(ui(16.)).flex_none().when(index == current, |slot| {
                            slot.child(
                                Icon::new(AppIcon::CurrentLine)
                                    .small()
                                    .text_color(accents(cx).current_line),
                            )
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .when(frame.source.is_none(), |name| {
                                    name.text_color(cx.theme().muted_foreground)
                                })
                                .child(frame.name),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_color(cx.theme().muted_foreground)
                                .child(place.unwrap_or_default()),
                        ),
                )
                .into_any_element()
        };
        frames.into_iter().enumerate().map(render).collect()
    }

    fn render_breakpoints(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let points = self.debugger.read(cx).breakpoints().to_vec();
        let render = |(index, point): (usize, olaria_core::debug::breakpoint::Breakpoint)| {
            let name = point.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let label = format!("{name}, linha {}", point.line + 1);
            let open = OpenBreakpoint(point.path.clone(), point.line);
            h_flex()
                .h(ui(26.))
                .px_2()
                .gap_2()
                .child(Icon::new(AppIcon::Breakpoint).small().text_color(accents(cx).breakpoint))
                .child(
                    Button::new(("breakpoint", index))
                        .ghost()
                        .xsmall()
                        .label(label.clone())
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(open.clone()))),
                )
                .children(point.condition.clone().map(|condition| {
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("quando {condition}"))
                }))
                .child(div().flex_1())
                .child(
                    Button::new(("delete", index))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                        .accessibility_label(format!("Remover o ponto de {label}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.debugger.update(cx, |debugger, cx| {
                                debugger.toggle_breakpoint(&point.path, point.line, cx);
                            });
                        })),
                )
                .into_any_element()
        };
        points.into_iter().enumerate().map(render).collect()
    }
}

impl BasePanel for DebugPanel {
    fn panel_name(&self) -> &'static str {
        "debug"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for DebugPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        SharedString::from(self.kind.label())
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for DebugPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.immediate {
            Some(immediate) => immediate.focus_handle(cx),
            None => self.focus_handle.clone(),
        }
    }
}

impl Render for DebugPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(immediate) = &self.immediate {
            return div().size_full().bg(editor_background(cx)).child(immediate.clone());
        }
        let debugger = self.debugger.read(cx);
        let reason = debugger.stopped().and_then(|stopped| stopped.reason.clone());
        let is_stopped = debugger.stopped().is_some();
        let has_rows = match self.kind {
            DebugPanelKind::Autos => !debugger.autos().is_empty(),
            DebugPanelKind::Locals => !debugger.locals().is_empty(),
            _ => !debugger.watched().is_empty(),
        };
        let tree = self.tree.clone().filter(|_| has_rows).map(IntoElement::into_any_element);
        let has_tree = tree.is_some();
        let (rows, empty) = match self.kind {
            DebugPanelKind::Autos => {
                (tree.into_iter().collect(), "Nenhuma variável nesta linha nem na anterior.")
            }
            DebugPanelKind::Locals => (tree.into_iter().collect(), "Nenhuma variável aqui."),
            DebugPanelKind::Watch => {
                (tree.into_iter().collect(), "Digite uma expressão para acompanhar o valor.")
            }
            DebugPanelKind::CallStack => (self.render_stack(cx), "Nenhuma chamada."),
            DebugPanelKind::Breakpoints => {
                (self.render_breakpoints(cx), "Clique na margem do código para criar um ponto.")
            }
            DebugPanelKind::Immediate => (Vec::new(), ""),
        };
        let needs_stop = matches!(
            self.kind,
            DebugPanelKind::Autos | DebugPanelKind::Locals | DebugPanelKind::CallStack
        );
        let empty = match needs_stop && !is_stopped {
            true if self.debugger.read(cx).is_active() => "O programa está em execução.",
            true => "Inicie a depuração para ver os valores.",
            false => empty,
        };
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .when_some(reason.filter(|_| needs_stop), |panel, reason| {
                panel.child(
                    h_flex()
                        .flex_none()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .text_color(cx.theme().danger)
                        .font_semibold()
                        .child(Icon::new(AppIcon::Error).small())
                        .child(reason),
                )
            })
            .when(self.kind == DebugPanelKind::Watch, |panel| {
                panel.child(
                    div().flex_none().p_2().child(
                        Input::new(&self.expression)
                            .id("watch-expression")
                            .small()
                            .aria_label("Adicionar expressão"),
                    ),
                )
            })
            .when(has_tree, |panel| panel.child(variables_header(cx)))
            .map(|panel| match rows.is_empty() {
                true => panel.child(
                    div().px_3().py_2().text_color(cx.theme().muted_foreground).child(empty),
                ),
                false => {
                    panel.child(v_flex().flex_1().min_h_0().overflow_y_scrollbar().children(rows))
                }
            })
    }
}
