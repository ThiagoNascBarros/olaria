//! "Publicar" (OLARIA-065): the page of publish profiles and `dotnet publish`.

use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, ClipboardItem, Context, Entity, Window};
use olaria_core::dotnet::{
    DotnetError,
    csproj::{Csproj, Scope},
    publish::{self, PublishError, PublishProfile},
};

use super::{Workspace, notify_error, run::DotnetCommand};
use crate::views::editor::{
    EditorView, OutputSource, PublishEvent, PublishPanel, PublishState, Target, TargetKind,
};

/// The frameworks the project targets, for "Estrutura de destino".
fn frameworks(project: &Path) -> Vec<String> {
    let Ok(csproj) = Csproj::read(project) else { return Vec::new() };
    let many = csproj.value("TargetFrameworks", &Scope::All).unwrap_or_default();
    let one = csproj.value("TargetFramework", &Scope::All).unwrap_or_default();
    let all = format!("{many};{one}");
    let mut list: Vec<String> =
        all.split(';').map(str::trim).filter(|it| !it.is_empty()).map(str::to_owned).collect();
    list.dedup();
    list
}

/// What a change on the page does to the disk, and the profile to show afterwards.
fn apply(project: &Path, event: &PublishEvent) -> Result<Option<PathBuf>, PublishError> {
    match event {
        PublishEvent::Create => {
            let framework = frameworks(project).into_iter().next().unwrap_or("net10.0".into());
            publish::create_folder_profile(project, &framework).map(|it| Some(it.file))
        }
        PublishEvent::Rename(file, name) => publish::rename(file, name).map(Some),
        PublishEvent::Delete(file) => publish::delete(file).map(|()| None),
        PublishEvent::Set(file, setting, value) => {
            publish::save(file, *setting, value).map(|()| Some(file.clone()))
        }
        _ => Ok(None),
    }
}

impl Workspace {
    /// "Publicar..." of a project, from the tree or the Compilar menu.
    pub(super) fn show_publish(
        &mut self,
        editor: &Entity<EditorView>,
        project: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (panel, _) = editor.update(cx, |editor, cx| editor.show_publish(&project, window, cx));
        self.reload_publish(&panel, None, window, cx);
    }

    pub(super) fn publish_target(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target.kind == TargetKind::Project {
            self.show_publish(editor, target.path, window, cx);
        }
    }

    fn reload_publish(
        &mut self,
        panel: &Entity<PublishPanel>,
        chosen: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = panel.read(cx).project().to_path_buf();
        let reading =
            cx.background_spawn(async move { (publish::list(&project), frameworks(&project)) });
        let panel = panel.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let (profiles, frameworks) = reading.await;
            panel
                .update_in(cx, |panel, window, cx| {
                    panel.set_profiles(profiles, frameworks, chosen, window, cx);
                })
                .ok();
        })
        .detach();
    }

    pub(super) fn on_publish_event(
        &mut self,
        panel: &Entity<PublishPanel>,
        event: &PublishEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PublishEvent::Publish(profile) => self.publish(panel, profile.clone(), window, cx),
            PublishEvent::OpenFolder(folder) => {
                let target = Target {
                    kind: TargetKind::Folder,
                    path: folder.clone(),
                    project: None,
                    name: None,
                };
                self.open_in_file_manager(target, window, cx);
            }
            PublishEvent::CopyPath(folder) => {
                cx.write_to_clipboard(ClipboardItem::new_string(folder.display().to_string()));
            }
            PublishEvent::CloseRequested => {}
            PublishEvent::Create
            | PublishEvent::Rename(..)
            | PublishEvent::Delete(_)
            | PublishEvent::Set(..) => {
                let project = panel.read(cx).project().to_path_buf();
                let event = event.clone();
                let writing = cx.background_spawn(async move { apply(&project, &event) });
                let target = panel.clone();
                cx.spawn_in(window, async move |this, cx| {
                    let result = writing.await;
                    this.update_in(cx, |this, window, cx| match result {
                        Ok(chosen) => this.reload_publish(&target, chosen, window, cx),
                        Err(error) => {
                            notify_error(error.to_string(), window, cx);
                            this.reload_publish(&target, None, window, cx);
                        }
                    })
                    .ok();
                })
                .detach();
            }
        }
    }

    /// Saves everything and runs `dotnet publish` with the profile; the page shows the result.
    fn publish(
        &mut self,
        panel: &Entity<PublishPanel>,
        profile: PublishProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = panel.read(cx).project().to_path_buf();
        let folder = project.parent().unwrap_or(&project).to_path_buf();
        let arguments = publish::publish_args(&project, &profile, self.settings.build.verbosity);
        let command = DotnetCommand { arguments, folder };
        let Some(publishing) =
            self.execute("Publicando...", OutputSource::Build, vec![command], false, window, cx)
        else {
            return notify_error("Aguarde a compilação em andamento terminar.", window, cx);
        };
        panel.update(cx, |panel, cx| panel.set_state(PublishState::Publishing, cx));
        let panel = panel.downgrade();
        self.run.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = publishing.await;
            let state = match &result {
                Ok(()) => PublishState::Done(profile.folder(&project)),
                Err(DotnetError::Cancelled) => PublishState::Idle,
                Err(_) => PublishState::Failed,
            };
            this.update_in(cx, |this, window, cx| {
                let line = match &state {
                    PublishState::Done(folder) => format!("Publicado em {}", folder.display()),
                    PublishState::Idle => "Publicação cancelada.".to_owned(),
                    _ => "A publicação falhou.".to_owned(),
                };
                this.log(OutputSource::Build, line, cx);
                if let Err(error) = &result
                    && !matches!(error, DotnetError::Cancelled)
                {
                    this.report_build_failure(error, window, cx);
                }
            })
            .ok();
            panel.update(cx, |panel, cx| panel.set_state(state, cx)).ok();
        }));
    }
}
