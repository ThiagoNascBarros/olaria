//! "Fontes de pacotes": the sources of every `nuget.config` that applies, with the file each one
//! comes from. Changes go to that file; new sources go to the user's.

use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, Styled as _,
    component::{
        ActiveTheme as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::Input,
        v_flex,
    },
    div,
};
use olaria_core::dotnet::nuget::sources::SourceChange;

use super::{SolutionPackagesEvent, SolutionPackagesPanel};
use crate::theme::ui;

fn shown_path(path: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home.as_deref().and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

impl SolutionPackagesPanel {
    fn add_source(&mut self, cx: &mut Context<Self>) {
        let name = self.source_name.read(cx).value().trim().to_owned();
        let url = self.source_url.read(cx).value().trim().to_owned();
        if name.is_empty() || url.is_empty() {
            self.message = Some("Informe o nome e a origem da fonte.".into());
            return cx.notify();
        }
        let config = self.user_config.clone();
        cx.emit(SolutionPackagesEvent::ChangeSource {
            config,
            change: SourceChange::Add { name, url },
        });
    }

    fn render_source_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        self.sources
            .iter()
            .enumerate()
            .map(|(index, source)| {
                let (config, name) = (source.origin.clone(), source.name.clone());
                let (remove_config, remove_name) = (config.clone(), name.clone());
                h_flex()
                    .px_2()
                    .py_1p5()
                    .gap_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Checkbox::new(("fonte-habilitada", index))
                            .checked(source.enabled)
                            .accessibility_label(format!("Habilitar {}", source.name))
                            .on_change(cx.listener(move |_, checked: &bool, _, cx| {
                                let name = name.clone();
                                let change = match checked {
                                    true => SourceChange::Enable { name },
                                    false => SourceChange::Disable { name },
                                };
                                cx.emit(SolutionPackagesEvent::ChangeSource {
                                    config: config.clone(),
                                    change,
                                });
                            })),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_semibold().child(source.name.clone()))
                            .child(div().text_sm().truncate().child(source.url.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(format!("Em {}", shown_path(&source.origin))),
                            ),
                    )
                    .child(
                        Button::new(("remover-fonte", index))
                            .small()
                            .ghost()
                            .label("Remover")
                            .accessibility_label(format!("Remover a fonte {}", source.name))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                let change = SourceChange::Remove { name: remove_name.clone() };
                                cx.emit(SolutionPackagesEvent::ChangeSource {
                                    config: remove_config.clone(),
                                    change,
                                });
                            })),
                    )
                    .into_any_element()
            })
            .collect()
    }

    pub(super) fn render_sources(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .flex_1()
            .p_4()
            .gap_3()
            .max_w(ui(860.))
            .child(div().text_lg().font_semibold().child("Fontes de pacotes"))
            .child(div().text_sm().text_color(muted).child(
                "Lidas dos nuget.config da pasta da solução e acima, depois o do usuário. A primeira fonte com o mesmo nome vale.",
            ))
            .child(
                v_flex()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded_md()
                    .children(self.render_source_rows(cx)),
            )
            .child(div().font_semibold().child("Adicionar fonte"))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().w(ui(180.)).child(Input::new(&self.source_name).id("source-name").aria_label("Nome da fonte")))
                    .child(div().flex_1().child(Input::new(&self.source_url).id("source-url").aria_label("Origem da fonte")))
                    .child(
                        Button::new("adicionar-fonte")
                            .small()
                            .primary()
                            .label("Adicionar")
                            .on_click(cx.listener(|this, _, _, cx| this.add_source(cx))),
                    ),
            )
            .child(div().text_xs().text_color(muted).child(format!(
                "Fontes novas vão para {}. Senhas ficam no chaveiro do sistema, nunca no nuget.config.",
                shown_path(&self.user_config)
            )))
            .children(self.message.clone().map(|message| div().text_sm().child(message)))
            .child(
                h_flex().child(
                    Button::new("voltar-pacotes")
                        .small()
                        .outline()
                        .label("Voltar aos pacotes")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.showing_sources = false;
                            cx.notify();
                        })),
                ),
            )
    }
}
