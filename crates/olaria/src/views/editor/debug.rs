//! Panels shown while debugging: variables, watch, call stack and breakpoints.

use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{ContextMenuExt as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use super::{
    ModuleList, RevealFile, ThreadList,
    breakpoints::{BreakpointList, BreakpointsEvent},
    immediate::Immediate,
    variables::{VariableTree, variables_header},
};
use crate::{
    actions::ToggleExternalCode,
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
    Threads,
    Modules,
}

impl DebugPanelKind {
    /// The ones that open with the program. The others, only when asked for.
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
            Self::Threads => "Threads",
            Self::Modules => "Módulos",
        }
    }
}

pub struct DebugPanel {
    kind: DebugPanelKind,
    /// Opened by the user, it stays when the program ends.
    kept: bool,
    debugger: Entity<Debugger>,
    /// The variables, in the panels that show them.
    tree: Option<Entity<VariableTree>>,
    immediate: Option<Entity<Immediate>>,
    breakpoints: Option<Entity<BreakpointList>>,
    /// "Threads" or "Módulos".
    list: Option<AnyView>,
    expression: Entity<InputState>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<BreakpointsEvent> for DebugPanel {}
impl EventEmitter<RevealFile> for DebugPanel {}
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
        let mut subscriptions = vec![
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
        let breakpoints = (kind == DebugPanelKind::Breakpoints)
            .then(|| cx.new(|cx| BreakpointList::new(debugger.clone(), window, cx)));
        subscriptions.extend(breakpoints.as_ref().map(|list| {
            cx.subscribe(list, |_, _, event: &BreakpointsEvent, cx| cx.emit(event.clone()))
        }));
        let list = match kind {
            DebugPanelKind::Threads => {
                Some(cx.new(|cx| ThreadList::new(debugger.clone(), window, cx)).into())
            }
            DebugPanelKind::Modules => {
                let modules = cx.new(|cx| ModuleList::new(debugger.clone(), window, cx));
                subscriptions.push(cx.subscribe(&modules, |_, _, event: &RevealFile, cx| {
                    cx.emit(event.clone());
                }));
                Some(modules.into())
            }
            _ => None,
        };
        Self {
            kind,
            kept,
            debugger,
            tree,
            immediate,
            breakpoints,
            list,
            expression,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn breakpoints(&self) -> Option<&Entity<BreakpointList>> {
        self.breakpoints.as_ref()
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
        let groups = !self.debugger.read(cx).options().show_external_code;
        let is_external = |index: usize| {
            frames.get(index).is_some_and(|frame| frame.source.is_none() && index != current)
        };
        // Only the first one of each run shows, for all of them.
        let hidden: Vec<_> = (0..frames.len())
            .map(|index| groups && is_external(index) && index > 0 && is_external(index - 1))
            .collect();
        let grouped: Vec<_> = (0..frames.len()).map(|at| groups && is_external(at)).collect();
        let render = |(index, frame): (usize, crate::integrations::debugger::Frame)| {
            let place = frame.source.as_ref().map(|(path, line)| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("{name}, linha {}", line + 1)
            });
            if grouped.get(index).copied().unwrap_or_default() {
                return h_flex()
                    .id(("external", index))
                    .aria_label("[Código externo]")
                    .h(ui(24.))
                    .pl(ui(32.))
                    .text_color(cx.theme().muted_foreground)
                    .child("[Código externo]")
                    .test_support()
                    .into_any_element();
            }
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
        let shown = frames.into_iter().enumerate();
        let shown = shown.filter(|(index, _)| !hidden.get(*index).copied().unwrap_or_default());
        shown.map(render).collect()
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
        match (&self.immediate, &self.breakpoints) {
            (Some(immediate), _) => immediate.focus_handle(cx),
            (_, Some(breakpoints)) => breakpoints.focus_handle(cx),
            _ => self.focus_handle.clone(),
        }
    }
}

impl Render for DebugPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(immediate) = &self.immediate {
            return div().size_full().bg(editor_background(cx)).child(immediate.clone());
        }
        if let Some(breakpoints) = &self.breakpoints {
            return div().size_full().bg(editor_background(cx)).child(breakpoints.clone());
        }
        if let Some(list) = &self.list {
            let panel = div().size_full().bg(editor_background(cx));
            return panel.track_focus(&self.focus_handle).child(list.clone());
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
            _ => (Vec::new(), ""),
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
        let is_stack = self.kind == DebugPanelKind::CallStack;
        let shows_external = self.debugger.read(cx).options().show_external_code;
        let panel = v_flex()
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
            });
        // Always there, so the panel is one element in every case.
        div().size_full().child(match is_stack {
            false => panel.into_any_element(),
            true => panel
                .id("call-stack")
                .context_menu(move |menu, _, _| {
                    let item = PopupMenuItem::new("Mostrar código externo");
                    menu.item(item.checked(shows_external).on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(ToggleExternalCode), cx);
                    }))
                })
                .into_any_element(),
        })
    }
}
