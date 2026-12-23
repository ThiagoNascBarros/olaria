//! The window "Pontos de Interrupção" (OLARIA-050).

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{ContextMenuExt as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::debug::breakpoint::{Breakpoint, BreakpointId};

use crate::{
    assets::AppIcon,
    integrations::debugger::{Debugger, breakpoint_icon},
    theme::{accents, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BreakpointsEvent {
    /// Request to show the line of a breakpoint, 0-based.
    Open(std::path::PathBuf, usize),
    Export,
    Import,
}

/// What is being typed in the list.
enum Editing {
    /// The function of a new breakpoint, in the first row.
    Function,
    /// The labels of this one.
    Labels(BreakpointId),
}

pub struct BreakpointList {
    debugger: Entity<Debugger>,
    search: Entity<InputState>,
    field: Entity<InputState>,
    editing: Option<Editing>,
    selected: Option<BreakpointId>,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<BreakpointsEvent> for BreakpointList {}

impl BreakpointList {
    pub fn new(debugger: Entity<Debugger>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Buscar"));
        let field = cx.new(|cx| InputState::new(window, cx));
        let subscriptions =
            [
                cx.observe(&debugger, |_, _, cx| cx.notify()),
                cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
                cx.subscribe_in(&field, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { .. } => {
                            this.finish_editing(cx);
                            this.focus_handle.focus(window, cx);
                        }
                        InputEvent::Blur => this.finish_editing(cx),
                        _ => {}
                    }
                }),
            ];
        Self {
            debugger,
            search,
            field,
            editing: None,
            selected: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// "Novo ponto de interrupção de função": a row to type the name in.
    pub fn add_function(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(Editing::Function, "Pedido.Calcular", "", window, cx);
    }

    /// "Editar rótulos".
    pub fn edit_labels(&mut self, id: BreakpointId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(point) = self.debugger.read(cx).breakpoint(id) else { return };
        let labels = point.labels.join(", ");
        self.selected = Some(id);
        self.edit(Editing::Labels(id), "entrada, pedidos", &labels, window, cx);
    }

    fn edit(
        &mut self,
        editing: Editing,
        hint: &'static str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing = Some(editing);
        self.field.update(cx, |field, cx| {
            field.set_placeholder(hint, window, cx);
            field.set_value(text.to_owned(), window, cx);
        });
        // The field is only there after the next drawing.
        let field = self.field.clone();
        window.defer(cx, move |window, cx| {
            field.update(cx, |field, cx| field.focus(window, cx));
        });
        cx.notify();
    }

    fn finish_editing(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.take() else { return };
        let text = self.field.read(cx).value().trim().to_owned();
        self.debugger.update(cx, |debugger, cx| match editing {
            Editing::Function => debugger.add_function_breakpoint(&text, cx),
            Editing::Labels(id) => {
                let labels = text.split(',').map(|label| label.trim().to_owned());
                let labels: Vec<_> = labels.filter(|label| !label.is_empty()).collect();
                debugger.change_breakpoint(id, |point| point.labels = labels, cx);
            }
        });
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" if self.editing.take().is_some() => self.focus_handle.focus(window, cx),
            "delete" if self.focus_handle.is_focused(window) => self.remove_selected(cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn remove_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.take() {
            self.debugger.update(cx, |debugger, cx| debugger.remove_breakpoint(id, cx));
        }
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let points = self.debugger.read(cx).breakpoints();
        let is_empty = points.is_empty();
        let all_off = !is_empty && points.iter().all(|point| !point.enabled);
        let has_selection = points.iter().any(|point| Some(point.id) == self.selected);
        let tool = |id: &'static str, icon: AppIcon, label: &'static str| {
            Button::new(id).ghost().xsmall().icon(Icon::new(icon)).tooltip(label).label(label)
        };
        let toggle = match all_off {
            true => tool("enable-all", AppIcon::Record, "Habilitar todos"),
            false => tool("disable-all", AppIcon::BreakpointDisabled, "Desabilitar todos"),
        };
        h_flex()
            .flex_none()
            .px_2()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                tool("new-function", AppIcon::Add, "Função")
                    .tooltip("Novo ponto de interrupção de função (Ctrl+K, B)")
                    .accessibility_label("Novo ponto de função")
                    .on_click(cx.listener(|this, _, window, cx| this.add_function(window, cx))),
            )
            .child(
                tool("remove", AppIcon::Dismiss, "Excluir")
                    .disabled(!has_selection)
                    .on_click(cx.listener(|this, _, _, cx| this.remove_selected(cx))),
            )
            .child(
                tool("remove-all", AppIcon::Delete, "Excluir todos").disabled(is_empty).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.debugger.update(cx, |debugger, cx| debugger.clear_breakpoints(cx));
                    }),
                ),
            )
            .child(toggle.disabled(is_empty).on_click(cx.listener(move |this, _, _, cx| {
                this.debugger.update(cx, |debugger, cx| debugger.enable_all(all_off, cx));
            })))
            .child(
                tool("export", AppIcon::Export, "Exportar")
                    .disabled(is_empty)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(BreakpointsEvent::Export))),
            )
            .child(
                tool("import", AppIcon::FolderOpen, "Importar")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(BreakpointsEvent::Import))),
            )
            .child(div().flex_1())
            .child(
                div().w(ui(180.)).child(
                    Input::new(&self.search)
                        .id("breakpoint-search")
                        .xsmall()
                        .aria_label("Buscar pontos de interrupção"),
                ),
            )
    }

    fn render_row(
        &self,
        point: &Breakpoint,
        hits: u64,
        is_unbound: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = point.id;
        let name = SharedString::from(point.name());
        let (icon, color) = match is_unbound {
            true => (AppIcon::Warning, cx.theme().warning),
            false => (breakpoint_icon(point), accents(cx).breakpoint),
        };
        let is_editing = matches!(self.editing, Some(Editing::Labels(it)) if it == id);
        let labels = match is_editing {
            true => Input::new(&self.field)
                .id("labels")
                .xsmall()
                .aria_label("Rótulos")
                .into_any_element(),
            false => SharedString::from(point.labels.join(", ")).into_any_element(),
        };
        let message = point.message.as_ref().map(|message| format!("escreve \"{message}\""));
        let conditions = [Some(point.conditions()).filter(|text| !text.is_empty()), message];
        let conditions = conditions.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let hits = point.hit_label(hits);
        let open = point.function.is_none().then(|| (point.path.clone(), point.line));
        let muted = cx.theme().muted_foreground;
        let this = cx.entity();
        line()
            .id(("breakpoint", id))
            .aria_label(format!("Ponto {name}: {hits}"))
            .when(self.selected == Some(id), |row| row.bg(cx.theme().list_active))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.selected = Some(id);
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |_, event: &gpui_kit::ClickEvent, _, cx| {
                if let Some((path, line)) = open.clone().filter(|_| event.click_count() == 2) {
                    cx.emit(BreakpointsEvent::Open(path, line));
                }
            }))
            .child(
                Checkbox::new(("enabled", id))
                    .checked(point.enabled)
                    .accessibility_label(format!("Habilitar {name}"))
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        let enabled = *checked;
                        this.debugger.update(cx, |debugger, cx| {
                            debugger.change_breakpoint(id, |point| point.enabled = enabled, cx);
                        });
                    })),
            )
            .child(div().id(("glyph", id)).child(Icon::new(icon).small().text_color(color)).when(
                is_unbound,
                |glyph| {
                    glyph.tooltip(|window, cx| {
                        let reason = "Este ponto não vai parar: o programa não carregou \
                                          código desta linha.";
                        Tooltip::new(reason).build(window, cx)
                    })
                },
            ))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(div().w(ui(260.)).flex_none().truncate().text_color(muted).child(conditions))
            .child(div().w(ui(150.)).flex_none().truncate().text_color(muted).child(hits))
            .child(div().w(ui(160.)).flex_none().truncate().child(labels))
            .test_support()
            .context_menu(move |menu, _, _| {
                let item = |label: &'static str| {
                    let this = this.clone();
                    move |act: fn(&mut Self, BreakpointId, &mut Window, &mut Context<Self>)| {
                        PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            this.update(cx, |this, cx| act(this, id, window, cx));
                        })
                    }
                };
                menu.item(item("Editar rótulos...")(Self::edit_labels))
                    .item(item("Redefinir contagem")(|this, id, _, cx| {
                        this.debugger.update(cx, |debugger, cx| debugger.reset_hits(id, cx));
                    }))
                    .separator()
                    .item(item("Excluir")(|this, id, _, cx| {
                        this.debugger.update(cx, |debugger, cx| debugger.remove_breakpoint(id, cx));
                    }))
            })
    }
}

fn line() -> gpui_kit::Div {
    h_flex().w_full().flex_none().h(ui(26.)).px_2().gap_2()
}

impl Focusable for BreakpointList {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BreakpointList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let search = self.search.read(cx).value();
        let debugger = self.debugger.read(cx);
        let points: Vec<_> = debugger
            .breakpoints()
            .iter()
            .filter(|point| point.matches(&search))
            .map(|point| (point.clone(), debugger.hits(point.id), debugger.is_unbound(point)))
            .collect();
        let has_points = !debugger.breakpoints().is_empty();
        let rows: Vec<_> = points
            .iter()
            .map(|(point, hits, is_unbound)| self.render_row(point, *hits, *is_unbound, cx))
            .collect();
        let new = matches!(self.editing, Some(Editing::Function)).then(|| {
            line()
                .child(Icon::new(AppIcon::Breakpoint).small().text_color(accents(cx).breakpoint))
                .child(
                    Input::new(&self.field)
                        .id("function")
                        .small()
                        .aria_label("Nome da função")
                        .font_family(cx.theme().mono_font_family.clone()),
                )
        });
        let empty = match has_points {
            true => "Nenhum ponto com esta busca.",
            false => "Clique na margem do código para criar um ponto.",
        };
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .track_focus(&self.focus_handle)
            .capture_key_down(cx.listener(Self::on_key))
            .child(self.render_bar(cx))
            .child(
                line()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .text_color(muted)
                    .child(div().w(ui(40.)).flex_none())
                    .child(div().flex_1().child("Nome"))
                    .child(div().w(ui(260.)).flex_none().child("Condição e ação"))
                    .child(div().w(ui(150.)).flex_none().child("Contagem de acertos"))
                    .child(div().w(ui(160.)).flex_none().child("Rótulos")),
            )
            .children(new)
            .when(rows.is_empty() && self.editing.is_none(), |list| {
                list.child(div().px_3().py_2().text_color(muted).child(empty))
            })
            .child(v_flex().flex_1().min_h_0().overflow_y_scrollbar().children(rows))
    }
}
