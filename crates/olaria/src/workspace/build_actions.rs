//! The commands of the menu "Compilar" (OLARIA-064).

use std::path::PathBuf;

use gpui_kit::{App, AppContext as _, Context, InteractiveElement as _, Stateful};
use olaria_core::dotnet::solution::SolutionKind;

use super::{Workspace, run::BuildKind};
use crate::{actions::*, views::editor::OutputSource};

impl Workspace {
    pub(super) fn build_actions(
        root: Stateful<gpui_kit::Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        root.on_action(cx.listener(|this, _: &BuildProject, window, cx| {
            this.build_current_project(BuildKind::Build, window, cx);
        }))
        .on_action(cx.listener(|this, _: &RebuildProject, window, cx| {
            this.build_current_project(BuildKind::Rebuild, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CleanProject, window, cx| {
            this.build_current_project(BuildKind::Clean, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CancelBuild, _, cx| this.cancel_build(cx)))
        .on_action(cx.listener(|this, _: &ShowLaunchProfiles, window, cx| {
            let project = this.current_project(cx);
            if let (Some(editor), Some(project)) = (this.editor().cloned(), project) {
                this.show_launch_profiles(&editor, project, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &PublishProject, window, cx| {
            if let (Some(editor), Some(project)) =
                (this.editor().cloned(), this.current_project(cx))
            {
                this.show_publish(&editor, project, window, cx);
            }
        }))
        .on_action(cx.listener(|this, action: &SetBuildVerbosity, window, cx| {
            let verbosity = action.0;
            this.change_settings(|settings| settings.build.verbosity = verbosity, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleBinaryLog, window, cx| {
            this.change_settings(
                |settings| settings.build.binlog = !settings.build.binlog,
                window,
                cx,
            );
        }))
    }

    /// The project "Compilar <Projeto>" acts on: the one of the file being edited, or else the
    /// startup project, as in Visual Studio.
    pub fn current_project(&self, cx: &App) -> Option<PathBuf> {
        let editor = self.editor()?.read(cx);
        let solution = editor.solution();
        let active = editor.active().map(|panel| panel.read(cx).document().path().to_path_buf());
        let of_file = active.and_then(|path| {
            let projects = solution.projects().into_iter().filter(|it| path.starts_with(it.dir()));
            projects.max_by_key(|it| it.dir().components().count()).map(|it| it.file.clone())
        });
        let single = match solution.kind {
            SolutionKind::Project => Some(solution.path.clone()),
            _ => None,
        };
        of_file.or_else(|| editor.run_choice().project.clone()).or(single)
    }

    fn build_current_project(
        &mut self,
        kind: BuildKind,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.current_project(cx) else {
            return self.build_solution(kind, window, cx);
        };
        if let Some(building) = self.build(kind, project, window, cx) {
            self.run.task = Some(cx.background_spawn(async move {
                building.await;
            }));
        }
    }

    /// "Cancelar" (Ctrl+Break): stops the build only, not the program running.
    fn cancel_build(&mut self, cx: &mut Context<Self>) {
        if let Some(building) = &self.run.building {
            building.cancel();
            self.log(OutputSource::Build, "Cancelando a compilação...", cx);
        }
    }
}
