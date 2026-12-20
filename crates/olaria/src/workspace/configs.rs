//! The active configuration and platform of the solution: read from the solution file, used by
//! build, run, debug, tests and the C# server, and changed by the Configuration Manager.

use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, Context, Entity, Subscription, Task, Window};
use olaria_core::dotnet::{
    configs::{BuildConfig, BuildStep, SolutionConfigs, build_plan, each_project},
    solution::{Solution, SolutionKind},
};

use super::{Workspace, notify_error};
use crate::views::{
    config_manager::{self, ConfigManager, ConfigManagerEvent},
    editor::EditorView,
};

#[derive(Default)]
pub(super) struct ConfigState {
    /// The solution's configurations, once read. `None` for a folder.
    pub(super) configs: Option<SolutionConfigs>,
    loading: Option<Task<()>>,
    /// The Configuration Manager while it is open.
    manager: Option<(Entity<ConfigManager>, Subscription)>,
}

/// The configurations of what is open; a standalone project has the implicit ones.
fn read_configs(solution: &Solution) -> Option<SolutionConfigs> {
    let projects = || solution.projects().into_iter().map(|p| p.file.clone()).collect();
    match solution.kind {
        SolutionKind::Folder => None,
        SolutionKind::Project => Some(SolutionConfigs::implicit(projects())),
        SolutionKind::Solution => Some(
            SolutionConfigs::read(solution.solution_file())
                .unwrap_or_else(|_| SolutionConfigs::implicit(projects())),
        ),
    }
}

impl Workspace {
    /// Reads the configurations of the solution again, in the background.
    pub(super) fn load_configs(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let solution = editor.read(cx).solution().clone();
        self.configs.loading = Some(cx.spawn(async move |this, cx| {
            let configs = cx.background_spawn(async move { read_configs(&solution) }).await;
            this.update(cx, |this, cx| {
                this.configs.loading = None;
                let lists = configs
                    .as_ref()
                    .map(|configs| (configs.configurations.clone(), configs.platforms.clone()));
                this.configs.configs = configs;
                let before = editor.read(cx).run_choice().build_config();
                editor.update(cx, |editor, cx| editor.set_configurations(lists, cx));
                if editor.read(cx).run_choice().build_config() != before {
                    this.restart_language_with_config(cx);
                }
            })
            .ok();
        }));
    }

    /// The active solution configuration, as the lists show it.
    pub(super) fn active_config(&self, cx: &gpui_kit::App) -> BuildConfig {
        self.editor().map(|editor| editor.read(cx).run_choice().build_config()).unwrap_or_default()
    }

    /// What `project` builds with when the solution is on the active configuration.
    pub(super) fn project_config(&self, project: &Path, cx: &gpui_kit::App) -> BuildConfig {
        let active = self.active_config(cx);
        match &self.configs.configs {
            Some(configs) => configs.project(&active, project).config,
            None => active,
        }
    }

    /// The `dotnet build` runs for `target`: the solution as the configurations say, or a project
    /// with what the solution maps it to.
    pub(super) fn build_steps(&self, target: &Path, cx: &gpui_kit::App) -> Vec<BuildStep> {
        let Some(editor) = self.editor() else { return Vec::new() };
        let solution = editor.read(cx).solution();
        let active = self.active_config(cx);
        let is_solution = solution.kind == SolutionKind::Solution && target == solution.path;
        let Some(configs) = self.configs.configs.as_ref().filter(|_| is_solution) else {
            return vec![BuildStep::project(target, &self.project_config(target, cx))];
        };
        // Unloaded projects are left out: the filter does it for a `.slnf`, the plan otherwise.
        let mut loaded = configs.clone();
        loaded.projects.retain(|project| solution.is_loaded(project));
        // A plain solution with unloaded projects builds the loaded ones, one by one.
        match solution.unloaded.is_empty() || solution.base.is_some() {
            true => build_plan(target, &loaded, &active),
            false => each_project(&loaded, &active),
        }
    }

    /// The lists in the toolbar changed the active configuration.
    pub(super) fn on_config_chosen(&mut self, cx: &mut Context<Self>) {
        self.schedule_session_save(cx);
        self.restart_language_with_config(cx);
    }

    /// The C# server evaluates the projects with the active configuration: MSBuild reads it from
    /// the environment, so the server starts again with it.
    pub(super) fn restart_language_with_config(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        if self.language.is_none() {
            return;
        }
        self.language = None;
        self.start_language(&editor, cx);
    }

    /// The `dotnet` the C# server runs with: the active configuration in its environment.
    pub(super) fn language_dotnet(&self, cx: &gpui_kit::App) -> olaria_core::dotnet::Dotnet {
        let active = self.active_config(cx);
        self.dotnet
            .clone()
            .with_variable("Configuration", active.configuration.clone())
            .with_variable("Platform", active.platform.clone())
    }

    /// Writes changed configurations to the solution file and shows them.
    pub(super) fn save_configs(
        &mut self,
        editor: &Entity<EditorView>,
        configs: SolutionConfigs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let file: PathBuf = editor.read(cx).solution().solution_file().to_path_buf();
        let writing = {
            let configs = configs.clone();
            cx.background_spawn(async move { write_configs(&configs, &file) })
        };
        cx.spawn_in(window, async move |this, cx| {
            let written = writing.await;
            this.update_in(cx, |this, window, cx| match written {
                Ok(()) => {
                    let lists = (configs.configurations.clone(), configs.platforms.clone());
                    this.configs.configs = Some(configs);
                    if let Some(editor) = this.editor().cloned() {
                        editor.update(cx, |editor, cx| editor.set_configurations(Some(lists), cx));
                    }
                }
                Err(error) => notify_error(error, window, cx),
            })
            .ok();
        })
        .detach();
    }
}

impl Workspace {
    /// "Gerenciador de Configurações...", from the lists or the "Compilar" menu.
    pub(super) fn show_config_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        let is_solution = editor.read(cx).solution().kind == SolutionKind::Solution;
        let Some(configs) = self.configs.configs.clone().filter(|_| is_solution) else {
            let message = "O Gerenciador de Configurações precisa de uma solução (.sln ou .slnx).";
            return notify_error(message, window, cx);
        };
        let names = configs
            .projects
            .iter()
            .map(|file| {
                let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                (file.clone(), name)
            })
            .collect();
        let active = self.active_config(cx);
        let manager = cx.new(|cx| ConfigManager::new(configs, active, names, window, cx));
        let subscription =
            cx.subscribe_in(&manager, window, move |this, _, event, window, cx| match event {
                ConfigManagerEvent::Changed(configs) => {
                    this.save_configs(&editor, configs.clone(), window, cx);
                }
                ConfigManagerEvent::Chosen(config) => {
                    editor.update(cx, |editor, cx| editor.choose_config(config.clone(), cx));
                }
            });
        self.configs.manager = Some((manager.clone(), subscription));
        config_manager::open(manager, window, cx);
    }

    /// The Configuration Manager while it is open, for tests.
    pub fn config_manager(&self) -> Option<&Entity<ConfigManager>> {
        self.configs.manager.as_ref().map(|(manager, _)| manager)
    }
}

fn write_configs(configs: &SolutionConfigs, file: &Path) -> Result<(), String> {
    configs.write(file).map_err(|error| error.to_string())
}
