//! Preferências: tema, escala, zoom e estado dos menus.

use gpui_kit::{App, AppContext as _, Context, Window};
use olaria_core::{
    config::settings::{Settings, ThemeChoice},
    terminal::SystemTerminal,
};

use super::{Screen, Workspace, notify_error};
use crate::{
    menus::MenuState,
    theme::{self, APP_SCALES, EDITOR_ZOOM_RANGE},
};

impl Workspace {
    pub(super) fn set_theme(
        &mut self,
        choice: ThemeChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_settings(|settings| settings.theme = choice, window, cx);
    }

    /// Muda as preferências, mostra o efeito e grava.
    pub(super) fn change_settings(
        &mut self,
        change: impl FnOnce(&mut Settings),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.settings.clone();
        change(&mut self.settings);
        if self.settings == before {
            return;
        }
        theme::apply(&self.settings, window, cx);
        if let Some(editor) = self.editor().cloned() {
            let settings = self.settings.clone();
            let ratio = f32::from(settings.app_scale) / f32::from(before.app_scale.max(1));
            editor.update(cx, |editor, cx| {
                editor.set_settings(settings, cx);
                editor.scale_docks(ratio, window, cx);
            });
        }
        let (saved, file) = (self.saved_settings.clone(), self.dirs.settings_file());
        cx.spawn_in(window, async move |this, cx| {
            // Uma gravação por vez, sempre com o valor mais novo: as da roda do mouse se juntam.
            let mut saved = saved.lock().await;
            let Ok(settings) = this.read_with(cx, |this, _| this.settings.clone()) else { return };
            if *saved == settings {
                return;
            }
            saved.clone_from(&settings);
            let saving = cx.background_spawn(async move { settings.save(&file) });
            if let Err(error) = saving.await {
                let message = format!("Não foi possível guardar as preferências: {error}");
                cx.update(|window, cx| notify_error(message, window, cx)).ok();
            }
        })
        .detach();
    }

    /// Próximo tamanho da lista, para cima ou para baixo.
    pub(super) fn step_scale(&mut self, larger: bool, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.settings.app_scale;
        let mut scales = APP_SCALES.into_iter();
        let next = match larger {
            true => scales.find(|scale| *scale > current),
            false => scales.rfind(|scale| *scale < current),
        };
        if let Some(next) = next {
            self.change_settings(|settings| settings.app_scale = next, window, cx);
        }
    }

    pub(super) fn step_zoom(&mut self, larger: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (smallest, largest) = EDITOR_ZOOM_RANGE;
        let current = self.settings.editor_zoom;
        let next = if larger { current + 10 } else { current.saturating_sub(10) };
        let next = next.clamp(smallest, largest);
        self.change_settings(|settings| settings.editor_zoom = next, window, cx);
    }

    pub(super) fn menu_state(&self, cx: &App) -> MenuState {
        MenuState {
            has_editor: self.screen == Screen::Editor,
            settings: self.settings.clone(),
            runs_outside: self.editor().is_some_and(|editor| editor.read(cx).run_choice().outside),
        }
    }

    /// Troca o terminal do sistema, para os testes.
    pub fn set_system_terminal(&mut self, terminal: SystemTerminal) {
        self.system_terminal = Some(terminal);
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }
}
