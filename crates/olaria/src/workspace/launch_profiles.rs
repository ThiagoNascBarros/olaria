//! "Perfis de Inicialização" and "Gerenciar Segredos do Usuário" (OLARIA-066).

use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, Context, Entity, Window};
use olaria_core::dotnet::{
    csproj::launch::{self, LaunchError},
    user_secrets,
};

use super::{Workspace, notify_error};
use crate::views::editor::{
    EditorView, LaunchProfilesEvent, LaunchProfilesPanel, Target, TargetKind,
};

impl Workspace {
    /// The screen of a project's launch profiles.
    pub(super) fn show_launch_profiles(
        &mut self,
        editor: &Entity<EditorView>,
        project: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel =
            editor.update(cx, |editor, cx| editor.show_launch_profiles(&project, window, cx));
        self.reload_launch_profiles(&panel, None, window, cx);
    }

    fn reload_launch_profiles(
        &mut self,
        panel: &Entity<LaunchProfilesPanel>,
        chosen: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = panel.read(cx).project().to_path_buf();
        let reading = cx.background_spawn(async move { launch::read_profiles(&project) });
        let panel = panel.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let read = reading.await;
            panel
                .update_in(cx, |panel, window, cx| match read {
                    Ok(profiles) => panel.set_profiles(profiles, chosen, window, cx),
                    Err(error) => notify_error(error.to_string(), window, cx),
                })
                .ok();
        })
        .detach();
    }

    pub(super) fn on_launch_profiles_event(
        &mut self,
        editor: &Entity<EditorView>,
        panel: &Entity<LaunchProfilesPanel>,
        event: &LaunchProfilesEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = panel.read(cx).project().to_path_buf();
        let (chosen, writing) = match event.clone() {
            LaunchProfilesEvent::OpenJson => {
                let file = launch::settings_file(&project);
                return self.open_launch_settings(editor, file, window, cx);
            }
            LaunchProfilesEvent::CloseRequested => return,
            LaunchProfilesEvent::Save { old, profile } => {
                let chosen = Some(profile.name.clone());
                let task = cx.background_spawn(async move {
                    launch::save_profile(&project, old.as_deref(), &profile)
                });
                (chosen, task)
            }
            LaunchProfilesEvent::Remove(name) => {
                let task =
                    cx.background_spawn(async move { launch::remove_profile(&project, &name) });
                (None, task)
            }
        };
        let (panel, editor) = (panel.clone(), editor.clone());
        cx.spawn_in(window, async move |this, cx| {
            let written: Result<(), LaunchError> = writing.await;
            this.update_in(cx, |this, window, cx| {
                if let Err(error) = written {
                    notify_error(error.to_string(), window, cx);
                }
                this.reload_launch_profiles(&panel, chosen, window, cx);
                // The list of the Iniciar button shows the new names.
                let choice = editor.read(cx).run_choice().clone();
                this.load_run_options(&editor, choice, cx);
            })
            .ok();
        })
        .detach();
    }

    /// A saved `launchSettings.json` shows on its open screen.
    pub(super) fn on_launch_settings_saved(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if path.file_name().is_none_or(|name| name != "launchSettings.json") {
            return;
        }
        let Some(editor) = self.editor().cloned() else { return };
        for panel in editor.read(cx).launch_profile_screens() {
            if launch::settings_file(panel.read(cx).project()) == path {
                self.reload_launch_profiles(&panel, None, window, cx);
            }
        }
    }

    /// "Gerenciar Segredos do Usuário": opens the project's `secrets.json`, creating what is
    /// missing first, as Visual Studio does.
    pub(super) fn manage_user_secrets(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target.kind != TargetKind::Project {
            return;
        }
        let home = self.dirs.home.clone();
        let project = target.path;
        let preparing = cx.background_spawn(async move { user_secrets::ensure(&project, &home) });
        let editor = editor.clone();
        cx.spawn_in(window, async move |this, cx| {
            let prepared = preparing.await;
            this.update_in(cx, |this, window, cx| match prepared {
                Ok(file) => this.open_file(&editor, file, None, window, cx),
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }
}
