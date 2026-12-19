//! The "Propriedades" tab: reads the project file, asks MSBuild for the values it does not
//! write, and writes each change to the `.csproj` in the background.

use std::{path::PathBuf, time::Duration};

use gpui_kit::{AppContext as _, Context, Entity, Window};
use olaria_core::dotnet::csproj::{
    Control, Csproj, CsprojEdit, Scope, configurations, edit_file, evaluate, evaluated_names,
    per_config_edits, states, usings,
};

use super::{Workspace, notify_error};
use crate::{
    dialogs::{Choice, Tone, ask},
    views::{
        editor::{EditorView, Target, TargetKind},
        project_properties::{ProjectPropertiesPanel, PropertiesEvent},
    },
};

/// Time MSBuild waits after a change, so a burst of changes evaluates once.
const EVALUATE_AFTER: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unsaved {
    Save,
    Discard,
}

/// What a change on the tab writes to the project file.
fn edits_for(panel: &ProjectPropertiesPanel, event: &PropertiesEvent) -> Vec<CsprojEdit> {
    let state = |name: &str| panel.states().iter().find(|s| s.spec.name == name);
    match event {
        PropertiesEvent::Set { name, scope, value } => match state(name).map(|s| s.spec.control) {
            Some(Control::BuildEvent) => {
                vec![CsprojEdit::SetTarget { name: name.clone(), exec: Some(value.clone()) }]
            }
            _ => vec![CsprojEdit::set(name, scope.clone(), value)],
        },
        PropertiesEvent::Reset { name } => match state(name) {
            Some(s) if s.spec.control == Control::BuildEvent => {
                vec![CsprojEdit::SetTarget { name: name.clone(), exec: None }]
            }
            Some(s) => {
                let mut edits =
                    vec![CsprojEdit::RemoveProperty { name: name.clone(), scope: Scope::All }];
                edits.extend(s.per_config.iter().map(|(scope, _)| CsprojEdit::RemoveProperty {
                    name: name.clone(),
                    scope: scope.clone(),
                }));
                edits
            }
            None => Vec::new(),
        },
        PropertiesEvent::PerConfiguration { name, on } => match state(name) {
            Some(s) => per_config_edits(s, *on, panel.configurations()),
            None => Vec::new(),
        },
        PropertiesEvent::AddUsing { include, metadata } => vec![CsprojEdit::SetItem {
            kind: "Using".into(),
            include: include.clone(),
            metadata: metadata.clone(),
        }],
        PropertiesEvent::RemoveUsing { include } => {
            vec![CsprojEdit::RemoveItem { kind: "Using".into(), include: include.clone() }]
        }
        PropertiesEvent::OpenProjectFile
        | PropertiesEvent::OpenLaunchProfiles
        | PropertiesEvent::CloseRequested => Vec::new(),
    }
}

impl Workspace {
    /// "Propriedades" (Alt+Enter) on a project: its tab, created or brought to the front.
    pub(super) fn show_project_properties(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target.kind != TargetKind::Project {
            return;
        }
        let (panel, created) =
            editor.update(cx, |editor, cx| editor.show_properties(&target.path, window, cx));
        if created {
            self.load_properties(panel, window, cx);
        }
    }

    /// Reads the project file and shows it at once; then asks MSBuild for the inherited values.
    pub(super) fn load_properties(
        &mut self,
        panel: Entity<ProjectPropertiesPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = panel.read(cx).project().to_path_buf();
        let dotnet = self.dotnet.clone();
        let target = panel.downgrade();
        let task = cx.spawn_in(window, async move |_, cx| {
            let file = project.clone();
            let read = cx.background_spawn(async move { Csproj::read(&file) }).await;
            let csproj = match read {
                Ok(csproj) => csproj,
                Err(error) => {
                    cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
                    return;
                }
            };
            let show = |csproj: &Csproj, cx: &mut gpui_kit::AsyncWindowContext| {
                target
                    .update_in(cx, |panel, window, cx| {
                        let configs = configurations(csproj);
                        let shown = states(csproj, panel.evaluated(), &configs);
                        panel.set_states(shown, usings(csproj), configs, window, cx);
                    })
                    .ok();
            };
            show(&csproj, cx);
            cx.background_executor().timer(EVALUATE_AFTER).await;
            let evaluated = cx
                .background_spawn(async move {
                    evaluate(&dotnet, &project, &evaluated_names(), "Debug")
                })
                .await;
            // Without the SDK the tab keeps the values of the file.
            if let Ok(evaluated) = evaluated {
                target.update(cx, |panel, _| panel.set_evaluated(evaluated)).ok();
                show(&csproj, cx);
            }
        });
        panel.update(cx, |panel, _| panel.set_loading(task));
    }

    pub(super) fn on_properties_event(
        &mut self,
        editor: &Entity<EditorView>,
        panel: &Entity<ProjectPropertiesPanel>,
        event: &PropertiesEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = panel.read(cx).project().to_path_buf();
        match event {
            PropertiesEvent::OpenProjectFile => self.open_file(editor, project, None, window, cx),
            PropertiesEvent::OpenLaunchProfiles => {
                let file = olaria_core::dotnet::csproj::launch::settings_file(&project);
                self.open_launch_settings(editor, file, window, cx);
            }
            PropertiesEvent::CloseRequested => {}
            _ => {
                let edits = edits_for(panel.read(cx), event);
                self.write_properties(editor, panel.clone(), edits, window, cx);
            }
        }
    }

    /// Opens `launchSettings.json`, creating an empty one first if the project has none.
    fn open_launch_settings(
        &mut self,
        editor: &Entity<EditorView>,
        file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = editor.clone();
        let path = file.clone();
        let created = cx.background_spawn(async move { create_launch_settings(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let created = created.await;
            this.update_in(cx, |this, window, cx| match created {
                Ok(()) => this.open_file(&editor, file, None, window, cx),
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    fn write_properties(
        &mut self,
        editor: &Entity<EditorView>,
        panel: Entity<ProjectPropertiesPanel>,
        edits: Vec<CsprojEdit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if edits.is_empty() {
            return;
        }
        let project = panel.read(cx).project().to_path_buf();
        let xml = editor.read(cx).find(&project, cx);
        let name = project.file_name().unwrap_or_default().to_string_lossy().into_owned();
        cx.spawn_in(window, async move |this, cx| {
            // Never write over changes typed in the project file's own tab.
            if let Some(xml) = xml.as_ref().filter(|xml| xml.read_with(cx, |x, _| x.is_dirty())) {
                let choices = vec![
                    Choice::new("Cancelar", Tone::Neutral, None),
                    Choice::new("Descartar", Tone::Danger, Some(Unsaved::Discard)),
                    Choice::new("Salvar", Tone::Primary, Some(Unsaved::Save)),
                ];
                let message = format!(
                    "{name} tem alterações não salvas. Salve ou descarte antes de mudar as propriedades."
                );
                let answer = ask(format!("Salvar ou descartar as alterações em {name}?"), message, choices, cx).await.flatten();
                let saved = match answer {
                    Some(Unsaved::Save) => Self::save_document(&this, xml, cx).await,
                    Some(Unsaved::Discard) => true,
                    None => false,
                };
                if !saved {
                    // The tab goes back to what the file says.
                    this.update_in(cx, |this, window, cx| this.load_properties(panel, window, cx)).ok();
                    return;
                }
            }
            let file = project.clone();
            let written = cx.background_spawn(async move { edit_file(&file, &edits) }).await;
            if let Err(error) = written {
                cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
                return;
            }
            if let Some(xml) = &xml {
                Self::reload(xml, project.clone(), cx).await;
            }
            this.update_in(cx, |this, window, cx| {
                if let Some((language, _)) = &this.language {
                    language.read(cx).did_change_files(std::slice::from_ref(&project));
                }
                this.load_properties(panel, window, cx);
            })
            .ok();
        })
        .detach();
    }
}

/// Creates an empty `launchSettings.json`, if there is none, so the tab has something to open.
fn create_launch_settings(path: &std::path::Path) -> std::io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, "{\n  \"profiles\": {}\n}\n")
}
