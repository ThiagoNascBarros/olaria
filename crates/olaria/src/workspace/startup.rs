//! "Definir como projeto de inicialização" and "Configurar projetos de inicialização...".

use gpui_kit::{Context, Entity, Window};

use super::Workspace;
use crate::views::{
    editor::{EditorView, Target, TargetKind},
    startup_projects::{Runnable, StartupChoice, configure_startup},
};

impl Workspace {
    pub(super) fn set_as_startup(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        if target.kind != TargetKind::Project {
            return;
        }
        editor.update(cx, |editor, cx| editor.set_startup_project(&target.path, cx));
        self.schedule_session_save(cx);
    }

    pub(super) fn configure_startup(
        &mut self,
        editor: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = editor.read(cx);
        let projects: Vec<Runnable> = view
            .run_options()
            .projects
            .iter()
            .map(|project| Runnable { name: project.name.clone(), file: project.file.clone() })
            .collect();
        let choice = view.run_choice().clone();
        let editor = editor.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let chosen =
                configure_startup(projects, choice.startup, choice.project, &choice.several, cx)
                    .await;
            let Some(StartupChoice { mode, project, several }) = chosen else { return };
            editor
                .update(cx, |editor, cx| editor.set_startup_mode(mode, project, several, cx))
                .ok();
            this.update(cx, |this, cx| this.schedule_session_save(cx)).ok();
        })
        .detach();
    }
}
