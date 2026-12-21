//! The startup project: chosen from the tree, from the dialog or by following the active file.

use std::path::{Path, PathBuf};

use gpui_kit::Context;
use olaria_core::{
    config::session::{StartupMode, set_startup},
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

    /// What the "Projetos de inicialização" dialog chose.
    pub fn set_startup_mode(
        &mut self,
        mode: StartupMode,
        project: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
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
        let startup = self.run_choice.project.clone();
        let runnable =
            self.run_options.projects.iter().map(|project| project.file.clone()).collect();
        self.explorer.update(cx, |explorer, cx| explorer.set_startup(startup, runnable, cx));
    }
}
