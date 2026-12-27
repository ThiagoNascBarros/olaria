//! The "Dependências" node: reads what each project uses in the background, audits the packages
//! one project at a time and edits the references.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use gpui_kit::{AppContext as _, Context, Entity, PathPromptOptions, SharedString, Task, Window};
use olaria_core::dotnet::{
    csproj::{CsprojEdit, edit_file},
    dependencies::{
        Dependencies, PackageFlag, assets, audit,
        references::{Graph, ReferenceChanges, relative, remove_edit},
    },
};

use super::{Workspace, notify_error, run::DotnetCommand};
use crate::views::{
    editor::{EditorView, Target, TargetKind},
    reference_manager::{
        self, ProjectChoice, ReferenceManager, ReferenceManagerEvent, ReferenceTab,
    },
};

/// The audit is run again after an hour, or as soon as the project is restored again.
const AUDIT_FOR: Duration = Duration::from_secs(60 * 60);
/// How long "Desfazer" stays in the status bar.
const UNDO_FOR: Duration = Duration::from_secs(10);
const OFFLINE: &str = "Não foi possível verificar vulnerabilidades (sem conexão)";

struct Audited {
    at: Instant,
    /// `project.assets.json` when the audit ran: a new restore asks for a new audit.
    restored_at: Option<SystemTime>,
    flags: Vec<(String, PackageFlag)>,
}

#[derive(Default)]
pub(super) struct DependencyState {
    loading: Option<Task<()>>,
    again: bool,
    audited: HashMap<PathBuf, Audited>,
    auditing: Option<Task<()>>,
    offline_noted: bool,
    undo: Option<Undo>,
    /// When each project was last restored, as last read.
    restored_at: HashMap<PathBuf, Option<SystemTime>>,
}

struct Undo {
    project: PathBuf,
    edits: Vec<CsprojEdit>,
    _expires: Task<()>,
}

fn modified(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|metadata| metadata.modified()).ok()
}

fn load_all(projects: Vec<PathBuf>) -> Vec<(PathBuf, Dependencies, Option<SystemTime>)> {
    projects
        .into_iter()
        .map(|file| {
            let restored_at = modified(&assets::file_of(&file));
            (file.clone(), Dependencies::load(&file), restored_at)
        })
        .collect()
}

fn edit(file: PathBuf, edits: Vec<CsprojEdit>) -> Result<(), String> {
    edit_file(&file, &edits).map_err(|error| error.to_string())
}

impl Workspace {
    /// Reads the dependencies of every project again. Cheap: the project files and
    /// `project.assets.json`, never `dotnet`.
    pub(super) fn refresh_dependencies(&mut self, cx: &mut Context<Self>) {
        if self.dependencies.loading.is_some() {
            self.dependencies.again = true;
            return;
        }
        let Some(editor) = self.editor().cloned() else { return };
        self.dependencies.loading = Some(cx.spawn(async move |this, cx| {
            loop {
                let projects: Vec<PathBuf> = editor.read_with(cx, |editor, _| {
                    let projects = editor.solution().projects().into_iter();
                    projects.filter(|project| project.exists).map(|p| p.file.clone()).collect()
                });
                let loaded = cx.background_spawn(async move { load_all(projects) }).await;
                let again = this.update(cx, |this, cx| {
                    this.show_dependencies(&editor, loaded, cx);
                    std::mem::take(&mut this.dependencies.again)
                });
                if !matches!(again, Ok(true)) {
                    break;
                }
            }
            this.update(cx, |this, cx| {
                this.dependencies.loading = None;
                this.audit_next(cx);
            })
            .ok();
        }));
    }

    fn show_dependencies(
        &mut self,
        editor: &Entity<EditorView>,
        loaded: Vec<(PathBuf, Dependencies, Option<SystemTime>)>,
        cx: &mut Context<Self>,
    ) {
        let explorer = editor.read(cx).explorer().clone();
        for (file, mut deps, restored_at) in loaded {
            self.dependencies.restored_at.insert(file.clone(), restored_at);
            if let Some(audited) = self.dependencies.audited.get(&file)
                && audited.restored_at == restored_at
            {
                deps.apply_audit(&audited.flags);
            }
            explorer.update(cx, |explorer, cx| explorer.set_dependencies(file, deps, cx));
        }
    }

    /// Audits the next restored project whose audit is missing or old, one at a time.
    fn audit_next(&mut self, cx: &mut Context<Self>) {
        if self.dependencies.auditing.is_some() {
            return;
        }
        let Some(editor) = self.editor().cloned() else { return };
        let explorer = editor.read(cx).explorer().clone();
        let projects: Vec<PathBuf> = editor
            .read(cx)
            .solution()
            .projects()
            .into_iter()
            .filter(|project| project.exists)
            .map(|project| project.file.clone())
            .collect();
        let due = projects.into_iter().find(|file| {
            let restored_at = self.dependencies.restored_at.get(file).copied().flatten();
            let restored = explorer
                .read(cx)
                .dependencies_of(file)
                .is_some_and(|deps| deps.restored && deps.has_packages());
            let fresh = self.dependencies.audited.get(file).is_some_and(|audited| {
                audited.restored_at == restored_at && audited.at.elapsed() < AUDIT_FOR
            });
            restored && !fresh
        });
        let Some(file) = due else { return };
        let dotnet = self.dotnet.clone();
        let restored_at = self.dependencies.restored_at.get(&file).copied().flatten();
        self.dependencies.auditing = Some(cx.spawn(async move |this, cx| {
            let checking = file.clone();
            let result = cx.background_spawn(async move { audit::run(&dotnet, &checking) }).await;
            this.update(cx, |this, cx| {
                this.dependencies.auditing = None;
                let flags = match result {
                    Ok(flags) => flags,
                    Err(_) => {
                        // No network: nothing on the nodes, a single line in the status bar.
                        if !std::mem::replace(&mut this.dependencies.offline_noted, true) {
                            editor.update(cx, |editor, cx| editor.set_note(OFFLINE, cx));
                        }
                        Vec::new()
                    }
                };
                let audited = Audited { at: Instant::now(), restored_at, flags };
                this.dependencies.audited.insert(file, audited);
                this.refresh_dependencies(cx);
            })
            .ok();
        }));
    }

    /// Writes the edits to the project file, reads it again and restores the packages.
    fn edit_references(
        &mut self,
        editor: &Entity<EditorView>,
        project: PathBuf,
        edits: Vec<CsprojEdit>,
        undo: Option<(String, Vec<CsprojEdit>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if edits.is_empty() {
            return;
        }
        let file = project.clone();
        let writing = cx.background_spawn(async move { edit(file, edits) });
        let editor = editor.clone();
        cx.spawn_in(window, async move |this, cx| {
            let written = writing.await;
            this.update_in(cx, |this, window, cx| {
                if let Err(error) = written {
                    return notify_error(error, window, cx);
                }
                match undo {
                    Some((note, edits)) => {
                        this.offer_undo(&editor, project.clone(), note, edits, cx)
                    }
                    None => this.forget_undo(&editor, cx),
                }
                this.refresh_dependencies(cx);
                let target =
                    Target { kind: TargetKind::Project, path: project, project: None, name: None };
                this.restore_packages(&editor, target, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn offer_undo(
        &mut self,
        editor: &Entity<EditorView>,
        project: PathBuf,
        note: String,
        edits: Vec<CsprojEdit>,
        cx: &mut Context<Self>,
    ) {
        let expires = cx.spawn({
            let editor = editor.downgrade();
            async move |this, cx| {
                cx.background_executor().timer(UNDO_FOR).await;
                this.update(cx, |this, cx| {
                    this.dependencies.undo = None;
                    editor.update(cx, |editor, cx| editor.set_undo(None, cx)).ok();
                })
                .ok();
            }
        });
        self.dependencies.undo = Some(Undo { project, edits, _expires: expires });
        editor.update(cx, |editor, cx| editor.set_undo(Some(note.into()), cx));
    }

    fn forget_undo(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        self.dependencies.undo = None;
        editor.update(cx, |editor, cx| editor.set_undo(None, cx));
    }

    /// "Desfazer" in the status bar: the inverse edit of the last removal.
    pub(super) fn undo_reference(
        &mut self,
        editor: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(undo) = self.dependencies.undo.take() else { return };
        self.edit_references(editor, undo.project, undo.edits, None, window, cx);
    }

    /// "Remover" (or `Delete`) on a package, a project reference or an assembly.
    pub(super) fn remove_reference(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(project), Some(name)) = (target.project.clone(), target.name.clone()) else {
            return;
        };
        let explorer = editor.read(cx).explorer().clone();
        let deps = explorer.read(cx).dependencies_of(&project).cloned().unwrap_or_default();
        let first = deps.frameworks.into_iter().next().unwrap_or_default();
        let dir = project.parent().unwrap_or(Path::new("/")).to_path_buf();
        let (edits, inverse, shown) = match target.kind {
            TargetKind::Package => {
                let Some(package) = first.packages.iter().find(|p| p.id == name) else { return };
                let metadata = match package.requested.is_empty() {
                    true => Vec::new(),
                    false => vec![("Version".into(), package.requested.clone())],
                };
                let restore = CsprojEdit::SetItem {
                    kind: "PackageReference".into(),
                    include: name.clone(),
                    metadata,
                };
                (vec![remove_edit("PackageReference", &name)], vec![restore], name)
            }
            TargetKind::ProjectReference => {
                let changes = ReferenceChanges {
                    remove_projects: vec![target.path.clone()],
                    ..ReferenceChanges::default()
                };
                let back = ReferenceChanges {
                    add_projects: vec![target.path.clone()],
                    ..ReferenceChanges::default()
                };
                let shown =
                    target.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let inverse = vec![CsprojEdit::SetItem {
                    kind: "ProjectReference".into(),
                    include: relative(&dir, &target.path),
                    metadata: Vec::new(),
                }];
                debug_assert!(!back.is_empty());
                (changes.edits(&project), inverse, shown)
            }
            TargetKind::Assembly => {
                let metadata = match target.path.as_os_str().is_empty() {
                    true => Vec::new(),
                    false => vec![("HintPath".into(), relative(&dir, &target.path))],
                };
                let restore = CsprojEdit::SetItem {
                    kind: "Reference".into(),
                    include: name.clone(),
                    metadata,
                };
                (vec![remove_edit("Reference", &name)], vec![restore], name)
            }
            _ => return,
        };
        let note = format!("Removido {shown}.");
        self.edit_references(editor, project, edits, Some((note, inverse)), window, cx);
    }

    /// "Instalar como dependência direta": the transitive package, at the version it has now.
    pub(super) fn install_as_direct(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(project), Some(name)) = (target.project.clone(), target.name.clone()) else {
            return;
        };
        let explorer = editor.read(cx).explorer().clone();
        let deps = explorer.read(cx).dependencies_of(&project).cloned().unwrap_or_default();
        let version = deps
            .frameworks
            .iter()
            .flat_map(|framework| &framework.packages)
            .flat_map(|package| flatten(&package.transitive))
            .find(|package| package.id == name)
            .and_then(|package| package.resolved.clone());
        let metadata = version.map(|version| vec![("Version".into(), version)]).unwrap_or_default();
        let edits =
            vec![CsprojEdit::SetItem { kind: "PackageReference".into(), include: name, metadata }];
        self.edit_references(editor, project, edits, None, window, cx);
    }

    /// "Abrir no nuget.org", at the version shown.
    pub(super) fn open_on_nuget(&mut self, target: Target, cx: &mut Context<Self>) {
        let Some(name) = target.name else { return };
        cx.open_url(&format!("https://www.nuget.org/packages/{name}"));
    }

    /// "Adicionar Referência de Projeto..." and "...de Assembly...": the Reference Manager.
    pub(super) fn show_reference_manager(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        tab: ReferenceTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = target.project.clone() else { return };
        let solution = editor.read(cx).solution().clone();
        let root = solution.root.clone();
        let others: Vec<_> = solution
            .projects()
            .into_iter()
            .filter(|other| other.exists && other.file != project)
            .cloned()
            .collect();
        let mut files: Vec<PathBuf> = others.iter().map(|other| other.file.clone()).collect();
        files.push(project.clone());
        // Reads the project files of the whole solution, so it happens in the background.
        let reading = cx.background_spawn(async move { Graph::read(&files) });
        let editor = editor.clone();
        cx.spawn_in(window, async move |this, cx| {
            let graph = reading.await;
            this.update_in(cx, |this, window, cx| {
                this.open_reference_manager(&editor, project, root, others, graph, tab, window, cx);
            })
            .ok();
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn open_reference_manager(
        &mut self,
        editor: &Entity<EditorView>,
        project: PathBuf,
        root: PathBuf,
        others: Vec<olaria_core::dotnet::solution::Project>,
        graph: Graph,
        tab: ReferenceTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let referenced = graph.references(&project).to_vec();
        let choices = others
            .into_iter()
            .map(|other| {
                let blocked = graph
                    .would_cycle(&project, &other.file)
                    .then(|| SharedString::from("criaria referência circular"));
                let shown_path =
                    other.file.strip_prefix(&root).unwrap_or(&other.file).display().to_string();
                ProjectChoice {
                    referenced: referenced.contains(&other.file),
                    name: other.name,
                    file: other.file,
                    shown_path,
                    blocked,
                }
            })
            .collect();
        let manager = cx.new(|cx| ReferenceManager::new(choices, tab, window, cx));
        let browsing =
            cx.subscribe_in(&manager, window, |this, manager, event, window, cx| match event {
                ReferenceManagerEvent::Browse => {
                    this.browse_assemblies(manager.clone(), window, cx)
                }
            });
        self.reference_manager = Some((manager.clone(), browsing));
        let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let this = cx.entity().downgrade();
        let editor = editor.clone();
        reference_manager::open(
            format!("Gerenciador de Referências - {name}"),
            manager,
            move |changes, window, cx| {
                this.update(cx, |this, cx| {
                    this.reference_manager = None;
                    let edits = changes.edits(&project);
                    this.edit_references(&editor, project.clone(), edits, None, window, cx);
                })
                .ok();
            },
            window,
            cx,
        );
    }

    fn browse_assemblies(
        &mut self,
        manager: Entity<ReferenceManager>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Adicionar".into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let dlls: Vec<PathBuf> = paths
                .into_iter()
                .filter(|path| path.extension().is_some_and(|extension| extension == "dll"))
                .collect();
            manager.update(cx, |manager, cx| manager.add_assemblies(dlls, cx));
        })
        .detach();
    }

    /// The Reference Manager while it is open, for tests.
    pub fn reference_manager(&self) -> Option<&Entity<ReferenceManager>> {
        self.reference_manager.as_ref().map(|(manager, _)| manager)
    }
}

fn flatten(
    packages: &[olaria_core::dotnet::dependencies::PackageDep],
) -> Vec<&olaria_core::dotnet::dependencies::PackageDep> {
    packages
        .iter()
        .flat_map(|package| std::iter::once(package).chain(flatten(&package.transitive)))
        .collect()
}

impl Workspace {
    /// "Atualizar todos": each direct package to its newest version, then a restore.
    pub(super) fn update_all_packages(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = target.project.clone() else { return };
        let explorer = editor.read(cx).explorer().clone();
        let mut ids: Vec<String> = explorer
            .read(cx)
            .dependencies_of(&project)
            .into_iter()
            .flat_map(|deps| &deps.frameworks)
            .flat_map(|framework| framework.packages.iter().map(|package| package.id.clone()))
            .collect();
        ids.dedup();
        let folder = project.parent().unwrap_or(Path::new("/")).to_path_buf();
        let commands = ids
            .into_iter()
            .map(|id| DotnetCommand {
                arguments: vec![
                    "add".into(),
                    project.clone().into_os_string(),
                    "package".into(),
                    id.into(),
                ],
                folder: folder.clone(),
            })
            .collect();
        let Some(updating) = self.execute(
            "Atualizando pacotes...",
            crate::views::editor::OutputSource::Packages,
            commands,
            false,
            window,
            cx,
        ) else {
            return;
        };
        let editor = editor.downgrade();
        self.run.task = Some(cx.spawn_in(window, async move |this, cx| {
            let note = match updating.await {
                Ok(()) => "Pacotes atualizados",
                Err(_) => "Falha ao atualizar os pacotes",
            };
            editor.update(cx, |editor, cx| editor.set_note(note, cx)).ok();
            this.update(cx, |this, cx| this.refresh_dependencies(cx)).ok();
        }));
    }
}
