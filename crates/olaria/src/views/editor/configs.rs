//! The "Configurações da solução" and "Plataformas da solução" lists of the toolbar.

use gpui_kit::{
    AnyElement, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    component::{
        Disableable as _, Sizable as _,
        button::Button,
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
    },
};
use olaria_core::dotnet::configs::BuildConfig;

use super::{EditorEvent, EditorView};

pub const MANAGER: &str = "Gerenciador de Configurações...";

impl EditorView {
    /// The lists of the solution; `None` turns them off, as for a folder.
    pub fn set_configurations(
        &mut self,
        lists: Option<(Vec<String>, Vec<String>)>,
        cx: &mut Context<Self>,
    ) {
        self.configurations = lists;
        // A configuration that is gone falls back to the first one, as in Visual Studio.
        if let Some((configurations, platforms)) = &self.configurations {
            let mut active = self.run_choice.build_config();
            if !configurations.contains(&active.configuration)
                && let Some(first) = configurations.first()
            {
                active.configuration = first.clone();
            }
            if !platforms.contains(&active.platform)
                && let Some(first) = platforms.first()
            {
                active.platform = first.clone();
            }
            if active != self.run_choice.build_config() {
                self.run_choice.set_build_config(&active);
            }
        }
        cx.notify();
    }

    /// Projects unloaded by hand, kept in the session; a filter's own are not.
    pub fn unloaded_by_hand(&self) -> Vec<std::path::PathBuf> {
        match self.solution.base {
            Some(_) => Vec::new(),
            None => self.solution.unloaded.iter().cloned().collect(),
        }
    }

    pub fn configurations(&self) -> Option<&(Vec<String>, Vec<String>)> {
        self.configurations.as_ref()
    }

    pub fn choose_config(&mut self, config: BuildConfig, cx: &mut Context<Self>) {
        if config == self.run_choice.build_config() {
            return;
        }
        self.run_choice.set_build_config(&config);
        cx.emit(EditorEvent::ConfigChosen);
        cx.notify();
    }

    pub(super) fn render_config_lists(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let active = self.run_choice.build_config();
        let list = |id: &'static str,
                    hint: &'static str,
                    label: String,
                    names: Vec<String>,
                    platform: bool| {
            let this = this.clone();
            let active = active.clone();
            let disabled = names.is_empty();
            Button::new(id)
                .small()
                .outline()
                .label(SharedString::from(label))
                .accessibility_label(hint)
                .tooltip(match disabled {
                    true => "Abra uma solução para escolher a configuração",
                    false => hint,
                })
                .disabled(disabled)
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for name in names.clone() {
                        let checked = match platform {
                            true => name == active.platform,
                            false => name == active.configuration,
                        };
                        let mut config = active.clone();
                        match platform {
                            true => config.platform = name.clone(),
                            false => config.configuration = name.clone(),
                        }
                        let this = this.clone();
                        menu = menu.item(PopupMenuItem::new(name).checked(checked).on_click(
                            move |_, _, cx| {
                                let config = config.clone();
                                this.update(cx, |this, cx| this.choose_config(config, cx));
                            },
                        ));
                    }
                    let this = this.clone();
                    menu.separator().item(PopupMenuItem::new(MANAGER).on_click(move |_, _, cx| {
                        this.update(cx, |_, cx| cx.emit(EditorEvent::ConfigManager));
                    }))
                })
        };
        let (configurations, platforms) = self.configurations.clone().unwrap_or_default();
        h_flex()
            .gap_1p5()
            .child(list(
                "run-configuration",
                "Configurações da solução",
                active.configuration.clone(),
                configurations,
                false,
            ))
            .child(list(
                "run-platform",
                "Plataformas da solução",
                active.platform.clone(),
                platforms,
                true,
            ))
            .into_any_element()
    }
}
