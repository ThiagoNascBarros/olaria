//! Step 3, "Informações adicionais": the controls come from the parameters of the template.

use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _,
    component::{
        ActiveTheme as _, Disableable as _, StyledExt as _,
        button::Button,
        checkbox::Checkbox,
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
};
use olaria_core::dotnet::templates::{
    Choice, Parameter, ParameterKind, Template, Values, catalog::supported_frameworks,
};

use super::{
    CreateStatus, NewProjectView, chips,
    configure::{error_line, field},
};
use crate::theme::ui;

impl NewProjectView {
    /// Values of the visible parameters at the start: the template defaults, and the framework of
    /// the active SDK when the template offers it.
    pub(super) fn defaults(&self, template: &Template) -> Values {
        let sdk = self.sdk.as_ref().and_then(|sdk| sdk.as_ref().ok());
        template
            .visible_parameters()
            .into_iter()
            .filter(|parameter| !matches!(parameter.kind, ParameterKind::Text { .. }))
            .map(|parameter| {
                let value = match (&parameter.kind, sdk) {
                    (ParameterKind::Choice { choices, .. }, Some(sdk))
                        if is_framework(parameter) =>
                    {
                        let offered = supported_frameworks(choices, sdk.major);
                        let active = sdk.framework();
                        match offered.iter().any(|choice| choice.value == active) {
                            true => active,
                            false => offered.first().map_or_else(
                                || parameter.default_value(),
                                |choice| choice.value.clone(),
                            ),
                        }
                    }
                    _ => parameter.default_value(),
                };
                (parameter.name.clone(), value)
            })
            .collect()
    }

    pub fn values(&self) -> &Values {
        &self.values
    }

    fn set_value(&mut self, name: &str, value: String, cx: &mut Context<Self>) {
        self.values.insert(name.to_owned(), value);
        cx.notify();
    }

    fn choices_of<'a>(&self, parameter: &'a Parameter, choices: &'a [Choice]) -> Vec<Choice> {
        match self.sdk.as_ref().and_then(|sdk| sdk.as_ref().ok()) {
            Some(sdk) if is_framework(parameter) => supported_frameworks(choices, sdk.major),
            _ => choices.to_vec(),
        }
    }

    fn control(
        &self,
        template: &Template,
        parameter: &Parameter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let enabled = template.is_enabled(parameter, &self.values) && !self.is_running();
        let name = parameter.name.clone();
        let current = self.values.get(&name).cloned().unwrap_or_else(|| parameter.default_value());
        let id = SharedString::from(format!("option-{name}"));
        let hint = (!parameter.description.is_empty()).then(|| {
            div()
                .pl_6()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .whitespace_normal()
                .child(parameter.description.clone())
        });
        match &parameter.kind {
            ParameterKind::Bool { invert, .. } => {
                let invert = *invert;
                let checked = current.eq_ignore_ascii_case("true") != invert;
                v_flex()
                    .gap_0p5()
                    .child(
                        Checkbox::new(id)
                            .label(parameter.label.clone())
                            .checked(checked)
                            .disabled(!enabled)
                            .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                this.set_value(&name, (*checked != invert).to_string(), cx);
                            })),
                    )
                    .children(hint)
                    .into_any_element()
            }
            ParameterKind::Choice { choices, .. } if choices.is_empty() => div().into_any_element(),
            ParameterKind::Choice { choices, .. } => {
                let choices = self.choices_of(parameter, choices);
                let shown = choices
                    .iter()
                    .find(|choice| choice.value.eq_ignore_ascii_case(&current))
                    .map_or_else(|| current.clone(), |choice| choice.label.clone());
                let this = cx.entity();
                let label = parameter.label.clone();
                v_flex()
                    .gap_1p5()
                    .child(div().font_semibold().child(label.clone()))
                    .child(
                        Button::new(id)
                            .outline()
                            .w(ui(420.))
                            .justify_between()
                            .label(shown)
                            .accessibility_label(label)
                            .disabled(!enabled)
                            .dropdown_caret(true)
                            .dropdown_menu(move |mut menu, _, _| {
                                for choice in &choices {
                                    let this = this.clone();
                                    let (name, value) = (name.clone(), choice.value.clone());
                                    let checked = value.eq_ignore_ascii_case(&current);
                                    menu = menu.item(
                                        PopupMenuItem::new(choice.label.clone())
                                            .checked(checked)
                                            .on_click(move |_, _, cx| {
                                                this.update(cx, |this, cx| {
                                                    this.set_value(&name, value.clone(), cx);
                                                });
                                            }),
                                    );
                                }
                                menu
                            }),
                    )
                    .into_any_element()
            }
            ParameterKind::Text { .. } => div().into_any_element(),
        }
    }

    fn render_status(&self, cx: &Context<Self>) -> Option<AnyElement> {
        match &self.status {
            CreateStatus::Idle => None,
            CreateStatus::Running(line) => Some(
                div()
                    .truncate()
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(cx.theme().muted_foreground)
                    .child(line.clone())
                    .into_any_element(),
            ),
            CreateStatus::Failed(message) => Some(error_line(message.clone(), cx)),
        }
    }

    pub(super) fn render_options(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(template) = self.template().cloned() else { return div().into_any_element() };
        let sdk: SharedString = match &self.sdk {
            None => "Procurando o .NET SDK...".into(),
            Some(Ok(sdk)) => format!(".NET {}.0 (SDK {})", sdk.major, sdk.full).into(),
            Some(Err(_)) => "Não encontrado".into(),
        };
        let sdk_error = self.sdk.as_ref().and_then(|sdk| sdk.as_ref().err().cloned());
        let parameters: Vec<&Parameter> = template
            .visible_parameters()
            .into_iter()
            .filter(|parameter| !matches!(parameter.kind, ParameterKind::Text { .. }))
            .collect();
        // Lists first and check boxes after, as on the screen of Visual Studio.
        let (lists, boxes): (Vec<&Parameter>, Vec<&Parameter>) = parameters
            .into_iter()
            .partition(|parameter| matches!(parameter.kind, ParameterKind::Choice { .. }));
        let lists: Vec<AnyElement> =
            lists.into_iter().map(|parameter| self.control(&template, parameter, cx)).collect();
        let boxes: Vec<AnyElement> =
            boxes.into_iter().map(|parameter| self.control(&template, parameter, cx)).collect();

        v_flex()
            .max_w(ui(720.))
            .gap_5()
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_base().font_semibold().child(format!(
                        "{} {}",
                        template.name,
                        template.language.label()
                    )))
                    .child(chips(&template, cx)),
            )
            .children(lists)
            .child(v_flex().gap_3().children(boxes))
            .child(field("Versão do .NET", h_flex().child(sdk), sdk_error, cx))
            .children(self.render_status(cx))
            .into_any_element()
    }
}

fn is_framework(parameter: &Parameter) -> bool {
    parameter.name.eq_ignore_ascii_case("Framework")
}
