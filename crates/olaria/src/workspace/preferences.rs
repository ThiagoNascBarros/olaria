//! Preferences: theme, scale, zoom and menu state.

use gpui_kit::{App, AppContext as _, Context, Window};
use olaria_core::{
    config::settings::{EditorVisuals, Settings, ThemeChoice},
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

    /// Changes the preferences, shows the effect and saves.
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
        if let Some((language, _)) = &self.language {
            let options = self.settings.language.clone();
            language.update(cx, |language, cx| language.set_options(options, cx));
        }
        if let Some(editor) = self.editor().cloned() {
            let settings = self.settings.clone();
            let ratio = f32::from(settings.app_scale) / f32::from(before.app_scale.max(1));
            editor.update(cx, |editor, cx| {
                editor.set_settings(settings, window, cx);
                editor.scale_docks(ratio, window, cx);
            });
        }
        let (saved, file) = (self.saved_settings.clone(), self.dirs.settings_file());
        cx.spawn_in(window, async move |this, cx| {
            // One save at a time, always with the newest value: mouse wheel ones are merged.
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

    /// Next list size, up or down.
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
            refactorings: self
                .editor()
                .and_then(|editor| editor.read(cx).active())
                .map(|panel| panel.read(cx).refactorings())
                .unwrap_or_default(),
            runs_outside: self.editor().is_some_and(|editor| editor.read(cx).run_choice().outside),
            word_wrap: self
                .editor()
                .and_then(|editor| editor.read(cx).active())
                .is_some_and(|panel| panel.read(cx).word_wrap()),
            outlining: self
                .editor()
                .and_then(|editor| editor.read(cx).active())
                .is_none_or(|panel| panel.read(cx).is_outlining()),
            is_debugging: self
                .editor()
                .is_some_and(|editor| editor.read(cx).debugger().read(cx).is_active()),
            calls: self
                .debugger(cx)
                .map(|it| it.read(cx).calls().iter().map(|(name, _)| name.clone()).collect())
                .unwrap_or_default(),
            attached: self.attached.as_ref().map(|attached| attached.name.clone()),
            is_building: self.run.building.is_some(),
            project: self.current_project(cx).map(|project| {
                project.file_stem().unwrap_or_default().to_string_lossy().into_owned()
            }),
            playlists: self
                .editor()
                .map(|editor| editor.read(cx).tests().read(cx).playlists().to_vec())
                .unwrap_or_default(),
            run_settings: self
                .editor()
                .map(|editor| editor.read(cx).tests().read(cx).run_settings().to_vec())
                .unwrap_or_default(),
        }
    }

    /// Turns an editor option on or off, in every open tab.
    pub(super) fn toggle_editor_option(
        &mut self,
        option: fn(&mut EditorVisuals) -> &mut bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_settings(
            |settings| {
                let value = option(&mut settings.editor.all);
                *value = !*value;
            },
            window,
            cx,
        );
    }

    /// Replaces the system terminal, for the tests.
    pub fn set_system_terminal(&mut self, terminal: SystemTerminal) {
        self.system_terminal = Some(terminal);
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }
}
