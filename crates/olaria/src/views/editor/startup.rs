//! The startup project: chosen from the tree, from the dialog or by following the active file.

use std::path::{Path, PathBuf};

use gpui_kit::Context;
use olaria_core::{
    config::session::{StartupAction, StartupMode, StartupProject, set_startup},
    dotnet::msbuild::startup_for,
};

use super::EditorView;

impl EditorView {
    pub fn run_options(&self) -> &super::RunOptions {
        &self.run_options
    }

    /// "Definir como projeto de inicialização".
    pub fn set_startup_project(&mut self, project: &Path, cx: &mut Context<Self>) {
        let profiles = self.run_options.profiles.get(project).cloned().unwrap_or_default();
        self.change_run(|choice| set_startup(choice, project, &profiles), cx);
    }

    /// What Start runs: each project, its launch profile and whether to debug it.
    pub fn starting(&self) -> Vec<(PathBuf, Option<String>, bool)> {
        let choice = &self.run_choice;
        if choice.startup != StartupMode::Multiple {
            let project =
                choice.project.clone().map(|project| (project, choice.profile.clone(), true));
            return project.into_iter().collect();
        }
        let is_there = |file: &Path| self.run_options.projects.iter().any(|it| it.file == file);
        let profile = |file: &Path| self.run_options.profiles.get(file)?.first().cloned();
        choice
            .started_together()
            .filter(|item| is_there(&item.project))
            .map(|item| {
                let debugs = item.action == StartupAction::Start;
                (item.project.clone(), profile(&item.project), debugs)
            })
            .collect()
    }

    /// What the "Projetos de inicialização" dialog chose.
    pub fn set_startup_mode(
        &mut self,
        mode: StartupMode,
        project: Option<PathBuf>,
        several: Vec<StartupProject>,
        cx: &mut Context<Self>,
    ) {
        self.run_choice.several = several;
        match (mode, project) {
            (StartupMode::Single, Some(project)) => self.set_startup_project(&project, cx),
            (mode, _) => self.change_run(|choice| choice.startup = mode, cx),
        }
    }

    /// With "Seleção atual", the project of the active file becomes the one Start runs.
    pub(super) fn follow_selection(&mut self, cx: &mut Context<Self>) {
        if self.run_choice.startup != StartupMode::CurrentSelection {
            return;
        }
        let active =
            self.active.as_ref().map(|panel| panel.read(cx).document().path().to_path_buf());
        let found = startup_for(&self.run_options.projects, &self.run_choice, active.as_deref());
        let Some(file) = found.map(|project| project.file.clone()) else { return };
        if self.run_choice.project.as_ref() != Some(&file) {
            let profiles = self.run_options.profiles.get(&file).cloned().unwrap_or_default();
            self.run_choice.project = Some(file);
            self.run_choice.profile = profiles.first().cloned();
            cx.notify();
        }
    }

    /// The tree shows the startup project in bold and offers the command on executables.
    pub(super) fn sync_explorer_startup(&self, cx: &mut Context<Self>) {
        let startup = match self.run_choice.startup {
            StartupMode::Multiple => {
                self.starting().into_iter().map(|(project, ..)| project).collect()
            }
            _ => self.run_choice.project.clone().into_iter().collect(),
        };
        let runnable =
            self.run_options.projects.iter().map(|project| project.file.clone()).collect();
        self.explorer.update(cx, |explorer, cx| explorer.set_startup(startup, runnable, cx));
    }
}
