//! The settings of a breakpoint, between the lines of the code (OLARIA-050).

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::debug::{
    breakpoint::{Breakpoint, BreakpointId, HitCount, HitRule},
    hit_rules::{Place, matches},
};

use crate::{
    assets::AppIcon,
    integrations::debugger::{Debugger, breakpoint_icon},
    theme::{accents, editor_background, ui},
};

/// Height it needs, in the scale of the interface.
pub(super) const HEIGHT: f32 = 178.;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BreakpointSettingsEvent {
    Close,
    /// The code around changed, and the line of the breakpoint, 0-based, with it.
    Moved(usize),
}

pub struct BreakpointSettings {
    debugger: Entity<Debugger>,
    id: BreakpointId,
    line: usize,
    condition: Entity<InputState>,
    hits: Entity<InputState>,
    rule: HitRule,
    filter: Entity<InputState>,
    message: Entity<InputState>,
    /// All of it, with the fields inside.
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<BreakpointSettingsEvent> for BreakpointSettings {}

impl BreakpointSettings {
    pub fn new(
        debugger: Entity<Debugger>,
        point: &Breakpoint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = |hint: &'static str, value: Option<String>| {
            let value = value.unwrap_or_default();
            cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(value))
        };
        let condition = field("item.Preco > 10", point.condition.clone());
        let hits = field("Sempre", point.hits.map(|hits| hits.count.to_string()));
        let filter = field("ThreadId == 5 && ProcessName == \"Api\"", point.filter.clone());
        let message = field("Item {item.Nome} em $FUNCTION", point.message.clone());
        let mut subscriptions: Vec<_> = [&condition, &hits, &filter, &message]
            .map(|field| {
                cx.subscribe(field, |this, _, event: &InputEvent, cx| match event {
                    InputEvent::Blur | InputEvent::PressEnter { .. } => this.apply(cx),
                    InputEvent::Change => cx.notify(),
                    InputEvent::Focus => {}
                })
            })
            .into();
        subscriptions.push(cx.observe(&debugger, |this, debugger, cx| {
            match debugger.read(cx).breakpoint(this.id).map(|point| point.line) {
                None => cx.emit(BreakpointSettingsEvent::Close),
                Some(line) if line != this.line => {
                    this.line = line;
                    cx.emit(BreakpointSettingsEvent::Moved(line));
                }
                Some(_) => {}
            }
            cx.notify();
        }));
        Self {
            debugger,
            id: point.id,
            line: point.line,
            condition,
            hits,
            rule: point.hits.map(|hits| hits.rule).unwrap_or_default(),
            filter,
            message,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn focus_first(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.condition.update(cx, |field, cx| field.focus(window, cx));
    }

    fn text(field: &Entity<InputState>, cx: &App) -> Option<String> {
        Some(field.read(cx).value().trim().to_owned()).filter(|text| !text.is_empty())
    }

    fn change(&self, change: impl FnOnce(&mut Breakpoint), cx: &mut Context<Self>) {
        let id = self.id;
        self.debugger.update(cx, |debugger, cx| debugger.change_breakpoint(id, change, cx));
    }

    /// Takes what is in the fields.
    pub fn apply(&self, cx: &mut Context<Self>) {
        let condition = Self::text(&self.condition, cx);
        let count = Self::text(&self.hits, cx).and_then(|count| count.parse().ok());
        let hits = count.map(|count| HitCount { rule: self.rule, count });
        let filter = Self::text(&self.filter, cx);
        let message = Self::text(&self.message, cx);
        self.change(
            |point| {
                point.when_changed &= condition.is_some();
                point.condition = condition;
                point.hits = hits;
                point.filter = filter;
                point.message = message;
            },
            cx,
        );
    }

    /// What is wrong in the fields.
    fn problem(&self, cx: &App) -> Option<String> {
        let count = Self::text(&self.hits, cx);
        if count.is_some_and(|count| count.parse::<u64>().is_err()) {
            return Some("A contagem de acertos é um número".to_owned());
        }
        matches(&Self::text(&self.filter, cx)?, &Place::default()).err()
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            self.apply(cx);
            cx.stop_propagation();
            cx.emit(BreakpointSettingsEvent::Close);
        }
    }

    fn render_header(&self, point: &Breakpoint, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .h(ui(28.))
            .gap_2()
            .child(Icon::new(breakpoint_icon(point)).small().text_color(accents(cx).breakpoint))
            .child(div().font_semibold().child("Configurações do ponto de interrupção"))
            .child(div().text_color(cx.theme().muted_foreground).child(point.name()))
            .child(div().flex_1())
            .children(
                self.problem(cx)
                    .map(|problem| div().text_color(cx.theme().danger).truncate().child(problem)),
            )
            .child(
                Button::new("close-settings")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                    .tooltip("Fechar (Esc)")
                    .accessibility_label("Fechar configurações do ponto")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.apply(cx);
                        cx.emit(BreakpointSettingsEvent::Close);
                    })),
            )
            .into_any_element()
    }

    /// The breakpoints this one can wait for.
    fn render_after(&self, point: &Breakpoint, cx: &mut Context<Self>) -> AnyElement {
        let debugger = self.debugger.read(cx);
        let now = point.after;
        let label = now.and_then(|id| debugger.breakpoint(id)).map(Breakpoint::name);
        let others: Vec<_> = debugger
            .breakpoints()
            .iter()
            .filter(|other| other.id != point.id)
            .map(|other| (Some(other.id), SharedString::from(other.name())))
            .collect();
        let choices: Vec<_> =
            std::iter::once((None, SharedString::from("Sempre"))).chain(others).collect();
        let this = cx.entity();
        Button::new("after")
            .xsmall()
            .outline()
            .label(label.unwrap_or_else(|| "Sempre".to_owned()))
            .accessibility_label("Habilitar somente depois de")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                choices.iter().fold(menu, |menu, (id, name)| {
                    let (this, id) = (this.clone(), *id);
                    menu.item(PopupMenuItem::new(name.clone()).checked(id == now).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                this.apply(cx);
                                this.change(|it| it.after = id, cx);
                            });
                        },
                    ))
                })
            })
            .into_any_element()
    }
}

fn row(title: &'static str) -> gpui_kit::Div {
    h_flex().h(ui(28.)).gap_2().child(div().w(ui(170.)).flex_none().child(title))
}

fn field(id: &'static str, label: &'static str, state: &Entity<InputState>, cx: &App) -> Input {
    Input::new(state)
        .id(id)
        .small()
        .aria_label(label)
        .font_family(cx.theme().mono_font_family.clone())
}

impl Focusable for BreakpointSettings {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BreakpointSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(point) = self.debugger.read(cx).breakpoint(self.id).cloned() else {
            return div().into_any_element();
        };
        let this = cx.entity();
        let when = |changed: bool| if changed { "Quando alterado" } else { "É verdadeira" };
        let changed = point.when_changed;
        let when_list = Button::new("when")
            .xsmall()
            .outline()
            .w(ui(150.))
            .flex_none()
            .label(when(changed))
            .accessibility_label("Quando a condição vale")
            .dropdown_caret(true)
            .dropdown_menu({
                let this = this.clone();
                move |menu, _, _| {
                    [false, true].into_iter().fold(menu, |menu, choice| {
                        let this = this.clone();
                        let item = PopupMenuItem::new(when(choice)).checked(choice == changed);
                        menu.item(item.on_click(move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                this.apply(cx);
                                this.change(|it| it.when_changed = choice, cx);
                            });
                        }))
                    })
                }
            });
        let rule = self.rule;
        let rule_list = Button::new("rule")
            .xsmall()
            .outline()
            .w(ui(150.))
            .flex_none()
            .label(rule.label())
            .accessibility_label("Regra da contagem")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                HitRule::ALL.into_iter().fold(menu, |menu, choice| {
                    let this = this.clone();
                    let item = PopupMenuItem::new(choice.label()).checked(choice == rule);
                    menu.item(item.on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            this.rule = choice;
                            this.apply(cx);
                            cx.notify();
                        });
                    }))
                })
            });
        let has_message = Self::text(&self.message, cx).is_some();
        v_flex()
            .id("breakpoint-settings")
            .aria_label("Configurações do ponto de interrupção")
            .test_support()
            .track_focus(&self.focus_handle)
            .size_full()
            // The mouse here is not over the code behind.
            .occlude()
            .capture_key_down(cx.listener(Self::on_key))
            .px_3()
            .py_1()
            .text_sm()
            .bg(editor_background(cx))
            .border_y_1()
            .border_color(accents(cx).breakpoint)
            .child(self.render_header(&point, cx))
            .child(row("Condição").child(when_list).child(field(
                "condition",
                "Condição",
                &self.condition,
                cx,
            )))
            .child(row("Contagem de acertos").child(rule_list).child(field(
                "hit-count",
                "Contagem de acertos",
                &self.hits,
                cx,
            )))
            .child(row("Filtro").child(field("filter", "Filtro", &self.filter, cx)))
            .child(
                row("Mensagem na Saída")
                    .child(field("message", "Mensagem na Saída", &self.message, cx))
                    .when(has_message, |row| {
                        row.child(
                            Checkbox::new("goes-on")
                                .label("Continuar a execução")
                                .checked(!point.stops_after_message)
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    let stops = !checked;
                                    this.apply(cx);
                                    this.change(|it| it.stops_after_message = stops, cx);
                                })),
                        )
                    }),
            )
            .child(
                h_flex()
                    .h(ui(28.))
                    .gap_2()
                    .child(
                        Checkbox::new("temporary")
                            .label("Remover depois de atingido")
                            .checked(point.temporary)
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                let temporary = *checked;
                                this.apply(cx);
                                this.change(|it| it.temporary = temporary, cx);
                            })),
                    )
                    .child(div().pl_4().child("Habilitar somente depois de:"))
                    .child(self.render_after(&point, cx)),
            )
            .into_any_element()
    }
}
