//! "Adicionar > Novo projeto", "Adicionar > Projeto existente" and "Remover da solução".

use crate::views::editor::OutputSource;
use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, Context, Entity, PathPromptOptions, WeakEntity, Window};
use olaria_core::dotnet::{
    project::NewProject,
    solution::Solution,
    solution_projects::{add_project, remove_project},
};

use super::{Screen, Workspace, notify_error};
use crate::{
    dialogs::confirm_remove_project,
    views::{
        editor::{EditorView, Target, TargetKind},
        new_project::{AddTo, CreateStatus, NewProjectView},
    },
};

/// The solution folder a project goes into: the one clicked, if any.
fn folder_of(target: &Target) -> Option<String> {
    let folder = target.path.to_string_lossy().into_owned();
    (target.kind == TargetKind::SolutionFolder && !folder.is_empty()).then_some(folder)
}

/// The project files of the solution, except `csproj`.
fn other_projects(solution: &Solution, csproj: &Path) -> Vec<PathBuf> {
    solution
        .projects()
        .into_iter()
        .map(|project| project.file.clone())
        .filter(|file| file != csproj)
        .collect()
}

/// Whether `path` belongs to the project at `csproj`: it is in the project's folder, but not in
/// the folder of another project of the solution that sits inside it.
fn belongs_to_project(path: &Path, csproj: &Path, others: &[PathBuf]) -> bool {
    let Some(dir) = csproj.parent() else { return false };
    path.starts_with(dir)
        && !others.iter().filter_map(|other| other.parent()).any(|other_dir| {
            other_dir != dir && other_dir.starts_with(dir) && path.starts_with(other_dir)
        })
}

impl Workspace {
    /// The "Criar um projeto" screen, adding to the open solution.
    pub(super) fn add_new_project(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let solution_file = editor.read(cx).solution().solution_file().to_path_buf();
        let adding = AddTo { solution_file, folder: folder_of(&target) };
        self.show_new_project(window, cx);
        if let Some(view) = self.new_project().cloned() {
            view.update(cx, |view, cx| view.set_adding_to(adding, window, cx));
        }
    }

    /// Creates the project next to the solution and adds it; on success, back to the editor
    /// with the new project shown.
    pub(super) fn create_in_solution(
        &mut self,
        view: Entity<NewProjectView>,
        project: NewProject,
        adding: AddTo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        view.update(cx, |view, cx| {
            view.set_status(CreateStatus::Running("Iniciando o dotnet...".into()), cx);
        });
        self.remember_template(&project);
        let request = project.clone();
        let dotnet = self.dotnet.clone();
        let (sender, lines) = async_channel::unbounded();
        let creation = cx.background_spawn({
            let adding = adding.clone();
            async move {
                let on_line = |line| {
                    sender.try_send(line).ok();
                };
                let folder = adding.folder.as_deref();
                project.create_in_solution(&dotnet, &adding.solution_file, folder, &on_line)
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let mut log = Vec::new();
            while let Ok(line) = lines.recv().await {
                log.push(line.clone());
                view.update(cx, |view, cx| view.set_status(CreateStatus::Running(line.into()), cx));
            }
            match creation.await {
                Ok(csproj) => {
                    this.update_in(cx, |this, window, cx| {
                        this.new_project = None;
                        this.show(Screen::Editor, window, cx);
                        this.log_lines(log, cx);
                        this.after_solution_change(Some(csproj.clone()), window, cx);
                        let dir = csproj.parent().unwrap_or(&csproj).to_path_buf();
                        let main = request
                            .template
                            .primary_outputs
                            .iter()
                            .filter(|path| !path.ends_with("proj"))
                            .map(|path| dir.join(path))
                            .chain([dir.join("Program.cs")])
                            .find(|path| path.is_file());
                        if let (Some(editor), Some(main)) = (this.editor().cloned(), main) {
                            this.open_file(&editor, main, None, window, cx);
                        }
                    })
                    .ok();
                }
                Err(error) => {
                    view.update(cx, |view, cx| {
                        view.set_status(CreateStatus::Failed(error.to_string().into()), cx);
                    });
                }
            }
        })
        .detach();
    }

    /// "Adicionar > Projeto existente": a `.csproj` chosen in the system picker.
    pub(super) fn add_existing_project(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let solution_file = editor.read(cx).solution().solution_file().to_path_buf();
        let folder = folder_of(&target);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Adicionar".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = match paths.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(error)) => {
                    cx.update(|window, cx| notify_error(format!("{error:#}"), window, cx)).ok();
                    None
                }
                Ok(Ok(None)) | Err(_) => None,
            };
            let Some(csproj) = picked else { return };
            if csproj.extension().is_none_or(|extension| extension != "csproj") {
                let message = "Escolha um arquivo de projeto C# (.csproj).";
                cx.update(|window, cx| notify_error(message, window, cx)).ok();
                return;
            }
            Self::add_existing_project_file(this, solution_file, csproj, folder, cx).await;
        })
        .detach();
    }

    pub(super) async fn add_existing_project_file(
        this: WeakEntity<Self>,
        solution_file: PathBuf,
        csproj: PathBuf,
        folder: Option<String>,
        cx: &mut gpui_kit::AsyncWindowContext,
    ) {
        let Ok(dotnet) = this.read_with(cx, |this, _| this.dotnet.clone()) else { return };
        let (sender, lines) = async_channel::unbounded();
        let adding = cx.background_spawn({
            let csproj = csproj.clone();
            async move {
                let on_line = |line| {
                    sender.try_send(line).ok();
                };
                add_project(&dotnet, &solution_file, &csproj, folder.as_deref(), &on_line)
            }
        });
        let mut log = Vec::new();
        while let Ok(line) = lines.recv().await {
            log.push(line);
        }
        let result = adding.await;
        this.update_in(cx, |this, window, cx| {
            this.log_lines(log, cx);
            match result {
                Ok(()) => this.after_solution_change(Some(csproj), window, cx),
                Err(error) => notify_error(error.to_string(), window, cx),
            }
        })
        .ok();
    }

    /// "Remover da solução": after confirming. The files stay; the project's tabs close.
    pub(super) fn remove_from_solution(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let solution_file = editor.read(cx).solution().solution_file().to_path_buf();
        let csproj = target.path;
        let name = csproj.file_stem().map(|stem| stem.to_string_lossy().into_owned());
        let name = name.unwrap_or_default();
        let others = other_projects(editor.read(cx).solution(), &csproj);
        let editor = editor.downgrade();
        let dotnet = self.dotnet.clone();
        cx.spawn_in(window, async move |this, cx| {
            if !confirm_remove_project(&name, cx).await {
                return;
            }
            let dirty = editor
                .read_with(cx, |editor, cx| {
                    editor
                        .dirty(cx)
                        .into_iter()
                        .filter(|panel| {
                            let path = panel.read(cx).document().path();
                            belongs_to_project(path, &csproj, &others)
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if !Self::confirm_discard(&this, dirty, cx).await {
                return;
            }
            let (sender, lines) = async_channel::unbounded();
            let removing = cx.background_spawn({
                let csproj = csproj.clone();
                async move {
                    let on_line = |line| {
                        sender.try_send(line).ok();
                    };
                    remove_project(&dotnet, &solution_file, &csproj, &on_line)
                }
            });
            let mut log = Vec::new();
            while let Ok(line) = lines.recv().await {
                log.push(line);
            }
            let result = removing.await;
            this.update_in(cx, |this, window, cx| {
                this.log_lines(log, cx);
                if let Err(error) = result {
                    return notify_error(error.to_string(), window, cx);
                }
                this.close_project_tabs(&csproj, &others, window, cx);
                this.after_solution_change(None, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn close_project_tabs(
        &mut self,
        csproj: &Path,
        others: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        editor.update(cx, |editor, cx| {
            let gone: Vec<_> = editor
                .documents()
                .filter(|panel| {
                    belongs_to_project(panel.read(cx).document().path(), csproj, others)
                })
                .cloned()
                .collect();
            for panel in &gone {
                editor.remove_document(panel, window, cx);
            }
        });
    }

    fn log_lines(&mut self, lines: Vec<String>, cx: &mut Context<Self>) {
        for line in lines {
            self.log(OutputSource::General, line, cx);
        }
    }

    /// Reads the solution again, rebuilds the tree and the project list, and shows `reveal`.
    fn after_solution_change(
        &mut self,
        reveal: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let path = editor.read(cx).solution().path.clone();
        // Reading the solution touches the disk, so it happens in the background (issue #36).
        let reading = cx.background_spawn(async move { Solution::open(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let result = reading.await;
            this.update_in(cx, |this, window, cx| {
                let solution = match result {
                    Ok(solution) => solution,
                    Err(error) => return notify_error(error.to_string(), window, cx),
                };
                editor.update(cx, |editor, cx| {
                    editor.set_solution(solution, cx);
                    if let Some(reveal) = reveal {
                        editor.explorer().update(cx, |explorer, cx| explorer.reveal(reveal, cx));
                    }
                });
                let choice = editor.read(cx).run_choice().clone();
                this.load_run_options(&editor, choice, cx);
                this.refresh_dependencies(cx);
                this.load_configs(cx);
                this.schedule_session_save(cx);
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::belongs_to_project;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_nested_project_keeps_its_own_files() {
        let api = PathBuf::from("/s/Api/Api.csproj");
        let nested = PathBuf::from("/s/Api/Tests/Tests.csproj");
        let others = [nested];
        assert!(belongs_to_project(Path::new("/s/Api/Program.cs"), &api, &others));
        assert!(!belongs_to_project(Path::new("/s/Api/Tests/Teste.cs"), &api, &others));
        assert!(!belongs_to_project(Path::new("/s/Dominio/Entidade.cs"), &api, &others));
    }
}
