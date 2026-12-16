//! Painéis que aparecem durante a depuração: variáveis, inspeção, pilha e pontos de interrupção.

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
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

use crate::{
    assets::AppIcon,
    integrations::debugger::{Debugger, VariableRow},
    theme::{accents, editor_background, ui},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugPanelKind {
    Locals,
    Watch,
    CallStack,
    Breakpoints,
}

impl DebugPanelKind {
    pub const ALL: [Self; 4] = [Self::Locals, Self::Watch, Self::CallStack, Self::Breakpoints];
}

/// Pedido para mostrar a linha de um ponto de interrupção.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenBreakpoint(pub std::path::PathBuf, pub usize);

pub struct DebugPanel {
    kind: DebugPanelKind,
    debugger: Entity<Debugger>,
    expression: Entity<InputState>,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<OpenBreakpoint> for DebugPanel {}
impl EventEmitter<PanelEvent> for DebugPanel {}

impl DebugPanel {
    pub fn new(
        kind: DebugPanelKind,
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
        Self {
            kind,
            debugger,
            expression,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn kind(&self) -> DebugPanelKind {
        self.kind
    }

    fn render_variables(&self, rows: Vec<VariableRow>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let removable = self.kind == DebugPanelKind::Watch;
        let mono = cx.theme().mono_font_family.clone();
        let render = |(index, row): (usize, VariableRow)| {
            let VariableRow { variable, depth, path, expanded } = row;
            let toggle = path.clone();
            let chevron = Button::new(("expand", index))
                .ghost()
                .xsmall()
                .icon(if expanded { IconName::ChevronDown } else { IconName::ChevronRight })
                .accessibility_label(match expanded {
                    true => format!("Recolher {path}"),
                    false => format!("Expandir {path}"),
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.debugger.update(cx, |debugger, cx| debugger.toggle_variable(&toggle, cx));
                }));
            h_flex()
                .h(ui(24.))
                .px_2()
                .gap_2()
                .border_b_1()
                .border_color(cx.theme().border.opacity(0.4))
                .child(
                    h_flex()
                        .w(ui(260.))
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
                .child(
                    div()
                        .id(("value", index))
                        .aria_label(format!("{path}: {}", variable.value))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(mono.clone())
                        .child(variable.value.replace('\n', " ")),
                )
                .child(
                    div()
                        .w(ui(220.))
                        .flex_none()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(variable.kind),
                )
                .when(removable && depth == 0, |line| {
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
        };
        rows.into_iter().enumerate().map(render).collect()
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
        SharedString::from(match self.kind {
            DebugPanelKind::Locals => "Locais",
            DebugPanelKind::Watch => "Inspeção",
            DebugPanelKind::CallStack => "Pilha de chamadas",
            DebugPanelKind::Breakpoints => "Pontos de interrupção",
        })
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for DebugPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DebugPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let debugger = self.debugger.read(cx);
        let reason = debugger.stopped().and_then(|stopped| stopped.reason.clone());
        let is_stopped = debugger.stopped().is_some();
        let (rows, empty) = match self.kind {
            DebugPanelKind::Locals => {
                let rows = debugger.locals();
                (self.render_variables(rows, cx), "Nenhuma variável aqui.")
            }
            DebugPanelKind::Watch => {
                let rows = debugger.watched();
                (self.render_variables(rows, cx), "Digite uma expressão para acompanhar o valor.")
            }
            DebugPanelKind::CallStack => (self.render_stack(cx), "Nenhuma chamada."),
            DebugPanelKind::Breakpoints => {
                (self.render_breakpoints(cx), "Clique na margem do código para criar um ponto.")
            }
        };
        let needs_stop = matches!(self.kind, DebugPanelKind::Locals | DebugPanelKind::CallStack);
        let empty =
            if needs_stop && !is_stopped { "O programa está em execução." } else { empty };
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
