//! One property: name, description, the control and the notes under it.

use gpui_kit::{
    AnyElement, App, Context, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
        StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::Input,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::dotnet::csproj::{Control, Origin, Page, PropertyState, Scope, scope_label};

use super::{ProjectPropertiesPanel, PropertiesEvent};
use crate::{assets::AppIcon, theme::ui};

pub(super) fn heading(page: Page, section: &str, cx: &App) -> AnyElement {
    h_flex()
        .pt(ui(18.))
        .pb_0p5()
        .gap_1()
        .text_size(ui(15.))
        .child(div().text_color(cx.theme().muted_foreground).child(format!("{} ›", page.label())))
        .child(div().font_semibold().child(section.to_owned()))
        .into_any_element()
}

/// The text with the searched part marked.
fn marked(text: &str, query: &str, bold: bool, cx: &App) -> AnyElement {
    let lower = text.to_lowercase();
    let query = query.trim().to_lowercase();
    let found = (!query.is_empty()).then(|| lower.find(&query)).flatten();
    let row = h_flex().when(bold, |row| row.font_semibold());
    match found.filter(|at| text.is_char_boundary(*at) && text.is_char_boundary(at + query.len())) {
        Some(at) => row
            .child(text[..at].to_owned())
            .child(
                div()
                    .rounded(ui(2.))
                    .bg(cx.theme().warning.opacity(0.35))
                    .child(text[at..at + query.len()].to_owned()),
            )
            .child(text[at + query.len()..].to_owned())
            .into_any_element(),
        None => row.child(text.to_owned()).into_any_element(),
    }
}

fn note(icon: AppIcon, text: impl Into<SharedString>, color: Hsla) -> AnyElement {
    h_flex()
        .gap_1p5()
        .text_size(ui(12.))
        .text_color(color)
        .child(Icon::new(icon).size(ui(14.)))
        .child(text.into())
        .into_any_element()
}

fn label_of(choices: &[(&str, &str)], value: &str) -> String {
    let found = choices.iter().find(|(v, _)| v.eq_ignore_ascii_case(value));
    match found {
        Some((_, label)) => (*label).to_owned(),
        None if value.is_empty() => "(padrão)".to_owned(),
        None => value.to_owned(),
    }
}

impl ProjectPropertiesPanel {
    fn choice(
        &self,
        state: &PropertyState,
        choices: &'static [(&'static str, &'static str)],
        id: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = state.spec.name;
        let current = state.value.clone();
        let this = cx.entity();
        Button::new(id)
            .outline()
            .w(ui(320.))
            .justify_between()
            .label(label_of(choices, &state.value))
            .accessibility_label(state.spec.label)
            .disabled(state.locked.is_some())
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (value, label) in choices {
                    let this = this.clone();
                    let item = PopupMenuItem::new(*label)
                        .checked(value.eq_ignore_ascii_case(&current))
                        .on_click(move |_, _, cx| {
                            this.update(cx, |_, cx| {
                                cx.emit(PropertiesEvent::Set {
                                    name: name.to_owned(),
                                    scope: Scope::All,
                                    value: (*value).to_owned(),
                                });
                            });
                        });
                    menu = menu.item(item);
                }
                menu
            })
            .into_any_element()
    }

    fn control(&self, state: &PropertyState, cx: &mut Context<Self>) -> AnyElement {
        let spec = state.spec;
        let id = |suffix: &str| SharedString::from(format!("prop:{}{suffix}", spec.name));
        match spec.control {
            Control::Check => {
                let name = spec.name;
                Checkbox::new(id(""))
                    .label(spec.description)
                    .accessibility_label(spec.label)
                    .checked(state.value.eq_ignore_ascii_case("true"))
                    .disabled(state.locked.is_some())
                    .on_change(cx.listener(move |_, checked: &bool, _, cx| {
                        cx.emit(PropertiesEvent::Set {
                            name: name.to_owned(),
                            scope: Scope::All,
                            value: checked.to_string(),
                        });
                    }))
                    .into_any_element()
            }
            Control::Choice(choices) => self.choice(state, choices, id(""), cx),
            Control::EditableChoice(choices) => h_flex()
                .gap_1()
                .child(self.text(state, None, cx))
                .child({
                    let name = spec.name;
                    let this = cx.entity();
                    Button::new(id(":choices"))
                        .outline()
                        .icon(Icon::new(IconName::ChevronDown).size(ui(12.)))
                        .accessibility_label(format!("Valores de {}", spec.label))
                        .disabled(state.locked.is_some())
                        .dropdown_menu(move |mut menu, _, _| {
                            for (value, label) in choices {
                                let this = this.clone();
                                menu = menu.item(PopupMenuItem::new(*label).on_click(
                                    move |_, _, cx| {
                                        this.update(cx, |_, cx| {
                                            cx.emit(PropertiesEvent::Set {
                                                name: name.to_owned(),
                                                scope: Scope::All,
                                                value: (*value).to_owned(),
                                            });
                                        });
                                    },
                                ));
                            }
                            menu
                        })
                })
                .into_any_element(),
            Control::Usings => self.usings(cx),
            Control::LaunchProfiles => Button::new(id(""))
                .outline()
                .label("Abrir interface de perfis de inicialização de depuração")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(PropertiesEvent::OpenLaunchProfiles)))
                .into_any_element(),
            Control::Text | Control::File | Control::Folder | Control::BuildEvent => {
                if state.per_config.is_empty() {
                    self.text(state, None, cx)
                } else {
                    let rows = state.per_config.iter().enumerate().map(|(index, (scope, _))| {
                        h_flex()
                            .gap_3()
                            .child(
                                div()
                                    .w(ui(140.))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(scope_label(scope)),
                            )
                            .child(self.text(state, Some(index), cx))
                    });
                    v_flex().gap_1p5().children(rows).into_any_element()
                }
            }
        }
    }

    fn text(&self, state: &PropertyState, index: Option<usize>, cx: &App) -> AnyElement {
        let spec = state.spec;
        let Some(field) = self.fields.get(&(spec.name, index)) else {
            return div().into_any_element();
        };
        let label = match index.and_then(|i| state.per_config.get(i)) {
            Some((scope, _)) => format!("{} em {}", spec.label, scope_label(scope)),
            None => spec.label.to_owned(),
        };
        let error = self.errors.contains_key(&(spec.name, index));
        // A single-line field would join the lines of a multi-line command.
        let locked = state.locked.is_some() || state.value.contains('\n');
        let width = if spec.control == Control::BuildEvent { 560. } else { 320. };
        div()
            .w(ui(width))
            .when(error, |field| field.rounded(ui(6.)).border_1().border_color(cx.theme().danger))
            .child(
                Input::new(field)
                    .id(SharedString::from(format!("field:{}:{index:?}", spec.name)))
                    .aria_label(label)
                    .disabled(locked),
            )
            .into_any_element()
    }

    fn usings(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.usings.iter().map(|item| {
            let include = item.include.clone();
            let extra: Vec<String> =
                item.metadata.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            h_flex()
                .gap_2()
                .h(ui(28.))
                .child(div().font_family("Cascadia Code").child(include.clone()))
                .child(div().text_color(cx.theme().muted_foreground).child(extra.join(", ")))
                .child(
                    Button::new(SharedString::from(format!("using:{include}")))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AppIcon::Delete).size(ui(12.)))
                        .accessibility_label(format!("Remover using {include}"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(PropertiesEvent::RemoveUsing { include: include.clone() });
                        })),
                )
        });
        v_flex()
            .gap_1()
            .children(rows)
            .child(
                h_flex()
                    .gap_1()
                    .child(div().w(ui(320.)).child(
                        Input::new(&self.new_using).id("new-using").aria_label("Novo using global"),
                    ))
                    .child(
                        Button::new("add-using")
                            .outline()
                            .label("Adicionar")
                            .on_click(cx.listener(|this, _, _, cx| this.add_using(cx))),
                    ),
            )
            .when_some(self.errors.get(&("Using", None)), |list, error| {
                list.child(note(AppIcon::Error, error.clone(), cx.theme().danger))
            })
            .into_any_element()
    }

    fn tools(&self, state: &PropertyState, cx: &mut Context<Self>) -> AnyElement {
        let spec = state.spec;
        let name = spec.name;
        let on = !state.per_config.is_empty();
        h_flex()
            .ml_auto()
            .gap_0p5()
            .when(spec.per_config && state.locked.is_none(), |tools| {
                tools.child(
                    Button::new(SharedString::from(format!("per-config:{name}")))
                        .ghost()
                        .small()
                        .selected(on)
                        .icon(Icon::new(AppIcon::Settings).size(ui(14.)))
                        .accessibility_label(format!("Especificar {} por configuração", spec.label))
                        .tooltip("Especificar valor por configuração")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(PropertiesEvent::PerConfiguration {
                                name: name.to_owned(),
                                on: !on,
                            });
                        })),
                )
            })
            .when((state.local || on) && state.locked.is_none(), |tools| {
                tools.child(
                    Button::new(SharedString::from(format!("reset:{name}")))
                        .ghost()
                        .small()
                        .icon(Icon::new(AppIcon::Reset).size(ui(14.)))
                        .accessibility_label(format!("Redefinir {}", spec.label))
                        .tooltip("Redefinir para o padrão")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(PropertiesEvent::Reset { name: name.to_owned() });
                        })),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_property(
        &self,
        state: &PropertyState,
        query: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let spec = state.spec;
        let muted = cx.theme().muted_foreground;
        let mut notes: Vec<AnyElement> = Vec::new();
        let field_errors = self.errors.iter().filter(|((name, _), _)| *name == spec.name);
        for (_, error) in field_errors.filter(|((name, _), _)| *name != "Using") {
            notes.push(note(
                AppIcon::Error,
                format!("{error} O valor não foi gravado."),
                cx.theme().danger,
            ));
        }
        if spec.control == Control::BuildEvent && state.value.contains('\n') {
            notes.push(note(
                AppIcon::Info,
                "Comando de várias linhas: edite no arquivo de projeto.",
                muted,
            ));
        }
        if let Some(condition) = &state.locked {
            notes.push(
                h_flex()
                    .gap_1p5()
                    .child(note(
                        AppIcon::Info,
                        format!("Definido por uma condição que a Olaria não edita ({condition})."),
                        muted,
                    ))
                    .child(
                        Button::new(SharedString::from(format!("xml:{}", spec.name)))
                            .link()
                            .small()
                            .label("Editar arquivo de projeto")
                            .on_click(
                                cx.listener(|_, _, _, cx| {
                                    cx.emit(PropertiesEvent::OpenProjectFile)
                                }),
                            ),
                    )
                    .into_any_element(),
            );
        } else if !state.local && state.per_config.is_empty() && !state.value.is_empty() {
            match &state.origin {
                Some(Origin::BuildProps(file)) => {
                    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    notes.push(note(
                        AppIcon::Info,
                        format!("Herdado de {name}. Mudar aqui grava no arquivo do projeto."),
                        muted,
                    ));
                }
                Some(Origin::Sdk) => notes.push(note(AppIcon::Info, "Valor padrão do SDK.", muted)),
                _ => {}
            }
        }
        let description = match spec.control {
            Control::Check => None,
            _ => Some(marked(spec.description, query, false, cx)),
        };
        v_flex()
            .py_2p5()
            .gap_1p5()
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.5))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div().text_size(ui(13.)).child(marked(spec.label, query, true, cx)),
                            )
                            .children(description.map(|d| div().text_color(muted).child(d))),
                    )
                    .child(self.tools(state, cx)),
            )
            .child(self.control(state, cx))
            .children(notes)
            .into_any_element()
    }
}
