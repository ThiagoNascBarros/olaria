//! "NuGet - Solução": reads the packages of every project, searches the sources, and applies a
//! batch of changes all or nothing, with `dotnet restore` at the end. Also the package sources
//! and the credentials of private ones, kept in the system keyring.

use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, AsyncWindowContext, Context, Entity, WeakEntity, Window};
use olaria_core::dotnet::{
    Dotnet,
    nuget::{
        self,
        central::CentralPackages,
        credentials::{self, Credential, Keyring},
        plan::{self, PackageChange, PlanError},
        solution::installed_in_solution,
        sources::{self, PackageSource, SourceChange},
    },
    solution::SolutionKind,
};

use super::{Workspace, notify_error};
use crate::{
    dialogs::{Choice, Tone, ask, ask_credentials},
    views::editor::{SolutionPackagesEvent, SolutionPackagesPanel},
};

/// At most this many lines of the preview list the changes; the rest are counted.
const PREVIEW_LINES: usize = 12;

fn preview(changes: &[PackageChange]) -> String {
    let mut lines: Vec<String> =
        changes.iter().take(PREVIEW_LINES).map(|c| format!("• {}", c.describe())).collect();
    if changes.len() > PREVIEW_LINES {
        lines.push(format!("e mais {} alterações", changes.len() - PREVIEW_LINES));
    }
    let projects: std::collections::BTreeSet<&Path> =
        changes.iter().map(|c| c.project.as_path()).collect();
    let count = match projects.len() {
        1 => "1 projeto".to_owned(),
        n => format!("{n} projetos"),
    };
    format!("Serão alterados {count}. Se a restauração falhar, nada muda.\n\n{}", lines.join("\n"))
}

fn restore(dotnet: &Dotnet, solution: &Path) -> Result<(), String> {
    let file = solution.to_string_lossy();
    let dir = solution.parent().unwrap_or(solution);
    dotnet.capture(&["restore", &file, "-nologo"], dir).map(|_| ()).map_err(|e| e.to_string())
}

fn write_batch(
    dotnet: &Dotnet,
    solution: &Path,
    changes: &[PackageChange],
    central: Option<&CentralPackages>,
) -> Result<(), PlanError> {
    let files = plan::plan(changes, central)?;
    plan::apply_all(&files, || restore(dotnet, solution))
}

fn convert(dotnet: &Dotnet, solution: &Path, projects: &[PathBuf]) -> Result<usize, PlanError> {
    let dir = solution.parent().unwrap_or(solution);
    let files = plan::convert_to_central(dir, projects)?;
    let count = files.len().saturating_sub(1);
    plan::apply_all(&files, || restore(dotnet, solution))?;
    Ok(count)
}

/// The sources, and the variables with the keyring's credential of each one that has it.
fn read_sources(dir: &Path, home: &Path) -> (Vec<PackageSource>, Vec<(String, String)>) {
    let sources = sources::read_sources(dir, home);
    let keyring = Keyring::default();
    let variables = sources
        .iter()
        .filter(|source| source.url.starts_with("http") && source.url != sources::NUGET_ORG)
        .filter_map(|source| {
            let credential = keyring.lookup(&source.url)?;
            Some((
                credentials::variable_name(&source.name),
                credentials::variable_value(&credential),
            ))
        })
        .collect();
    (sources, variables)
}

fn store_credential(url: &str, credential: &Credential) -> Result<(), String> {
    Keyring::default().store(url, credential).map_err(|e| e.to_string())
}

impl Workspace {
    fn solution_file(&self, cx: &gpui_kit::App) -> Option<PathBuf> {
        let editor = self.editor()?.read(cx);
        (editor.solution().kind == SolutionKind::Solution)
            .then(|| editor.solution().solution_file().to_path_buf())
    }

    /// "Gerenciar pacotes NuGet para a solução...".
    pub(super) fn show_solution_packages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        if self.solution_file(cx).is_none() {
            return notify_error(
                "Os pacotes da solução precisam de uma solução (.sln ou .slnx).",
                window,
                cx,
            );
        }
        let config = sources::user_config(&self.dirs.home);
        let (panel, created) =
            editor.update(cx, |editor, cx| editor.show_solution_packages(config, window, cx));
        if created {
            self.load_package_sources(&panel, cx);
            self.load_solution_packages(&panel, false, window, cx);
        }
    }

    fn packages_panel(&self, cx: &gpui_kit::App) -> Option<Entity<SolutionPackagesPanel>> {
        self.editor()?.read(cx).solution_packages().cloned()
    }

    pub(super) fn on_solution_packages_event(
        &mut self,
        event: SolutionPackagesEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.packages_panel(cx) else { return };
        match event {
            SolutionPackagesEvent::Search { text, source, prerelease } => {
                self.search_packages(&panel, text, source, prerelease, cx);
            }
            SolutionPackagesEvent::Refresh { prerelease } => {
                self.load_solution_packages(&panel, prerelease, window, cx);
            }
            SolutionPackagesEvent::Apply(changes) => self.apply_packages(changes, window, cx),
            SolutionPackagesEvent::ConvertToCentral => self.convert_to_central(window, cx),
            SolutionPackagesEvent::ChangeSource { config, change } => {
                self.change_package_source(&panel, config, change, cx);
            }
            SolutionPackagesEvent::CloseRequested => {}
        }
    }

    fn load_solution_packages(
        &mut self,
        panel: &Entity<SolutionPackagesPanel>,
        prerelease: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(solution) = self.solution_file(cx) else { return };
        let dotnet = self.dotnet.clone();
        let panel = panel.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let dir = solution.parent().unwrap_or(&solution).to_path_buf();
            let file = solution.clone();
            let read = cx
                .background_spawn(async move {
                    (installed_in_solution(&dotnet, &file, prerelease), CentralPackages::find(&dir))
                })
                .await;
            let (rows, central) = read;
            match rows {
                Ok(rows) => {
                    panel.update(cx, |panel, cx| panel.set_packages(rows, central, cx)).ok();
                }
                Err(error) => {
                    let text = error.to_string();
                    panel
                        .update(cx, |panel, cx| panel.set_message(Some(text.clone().into()), cx))
                        .ok();
                    if credentials::needs_credentials(&text) {
                        Self::ask_source_login(&this, &text, cx).await;
                    }
                }
            }
        })
        .detach();
    }

    fn load_package_sources(
        &mut self,
        panel: &Entity<SolutionPackagesPanel>,
        cx: &mut Context<Self>,
    ) {
        let Some(solution) = self.solution_file(cx) else { return };
        let home = self.dirs.home.clone();
        let panel = panel.downgrade();
        cx.spawn(async move |this, cx| {
            let dir = solution.parent().unwrap_or(&solution).to_path_buf();
            let (sources, variables) =
                cx.background_spawn(async move { read_sources(&dir, &home) }).await;
            this.update(cx, |this, _| {
                for (name, value) in variables {
                    this.dotnet = this.dotnet.clone().with_variable(name, value);
                }
            })
            .ok();
            panel.update(cx, |panel, cx| panel.set_sources(sources, cx)).ok();
        })
        .detach();
    }

    fn search_packages(
        &mut self,
        panel: &Entity<SolutionPackagesPanel>,
        text: String,
        source: Option<String>,
        prerelease: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(solution) = self.solution_file(cx) else { return };
        let dotnet = self.dotnet.clone();
        let panel = panel.downgrade();
        self.packages_search = Some(cx.spawn(async move |_, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            let dir = solution.parent().unwrap_or(&solution).to_path_buf();
            let found = cx
                .background_spawn(async move {
                    nuget::search_in(&dotnet, &text, &dir, source.as_deref(), prerelease)
                })
                .await;
            panel
                .update(cx, |panel, cx| match found {
                    Ok(found) => panel.set_found(found, cx),
                    Err(error) => panel.set_message(Some(error.to_string().into()), cx),
                })
                .ok();
        }));
    }

    /// Preview, then the batch: every file or none.
    fn apply_packages(
        &mut self,
        changes: Vec<PackageChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if changes.is_empty() {
            return;
        }
        let Some(panel) = self.packages_panel(cx) else { return };
        let central = panel.read(cx).central().cloned();
        let mut touched: Vec<PathBuf> = changes.iter().map(|c| c.project.clone()).collect();
        touched.extend(central.as_ref().map(|c| c.file.clone()));
        let unsaved = self.editor().is_some_and(|editor| {
            let editor = editor.read(cx);
            editor
                .dirty(cx)
                .iter()
                .any(|doc| touched.iter().any(|p| doc.read(cx).document().path() == p))
        });
        if unsaved {
            let message =
                "Há alterações não salvas num arquivo de projeto. Salve antes de mudar os pacotes.";
            return notify_error(message, window, cx);
        }
        let text = preview(&changes);
        cx.spawn_in(window, async move |this, cx| {
            let choices = vec![
                Choice::new("Cancelar", Tone::Neutral, false),
                Choice::new("Aplicar", Tone::Primary, true),
            ];
            if ask("Alterar pacotes da solução", text, choices, cx).await != Some(true) {
                return;
            }
            Self::run_batch(this, changes, central, true, cx).await;
        })
        .detach();
    }

    async fn run_batch(
        this: WeakEntity<Self>,
        changes: Vec<PackageChange>,
        central: Option<CentralPackages>,
        retry: bool,
        cx: &mut AsyncWindowContext,
    ) {
        let Ok(Some((dotnet, solution, panel))) = this.update(cx, |this, cx| {
            let panel = this.packages_panel(cx)?;
            panel.update(cx, |panel, cx| panel.set_busy(true, cx));
            Some((this.dotnet.clone(), this.solution_file(cx)?, panel))
        }) else {
            return;
        };
        let batch = changes.clone();
        let central_now = central.clone();
        let result = cx
            .background_spawn(async move {
                write_batch(&dotnet, &solution, &batch, central_now.as_ref())
            })
            .await;
        panel.update(cx, |panel, cx| panel.set_busy(false, cx));
        match result {
            Ok(()) => {
                this.update_in(cx, |this, window, cx| {
                    let prerelease = panel.read(cx).prerelease();
                    this.load_solution_packages(&panel, prerelease, window, cx);
                    this.refresh_dependencies(cx);
                    if let Some(editor) = this.editor() {
                        editor.update(cx, |editor, cx| {
                            editor.set_note("Pacotes da solução atualizados", cx)
                        });
                    }
                })
                .ok();
            }
            Err(PlanError::Restore(output)) if retry && credentials::needs_credentials(&output) => {
                if Self::ask_source_login(&this, &output, cx).await {
                    Box::pin(Self::run_batch(this, changes, central, false, cx)).await;
                }
            }
            Err(error) => {
                cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
            }
        }
    }

    /// A source answered 401: asks the login once, keeps it in the keyring and gives it to
    /// `dotnet`. `true` when there is a credential to try again with.
    async fn ask_source_login(
        this: &WeakEntity<Self>,
        output: &str,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let source = this
            .update(cx, |this, cx| {
                let panel = this.packages_panel(cx)?;
                let sources = panel.read(cx).sources().to_vec();
                let private = sources.iter().filter(|s| s.enabled && s.url != sources::NUGET_ORG);
                let named =
                    private.clone().find(|s| output.contains(&s.url) || output.contains(&s.name));
                named.or(private.clone().next()).cloned()
            })
            .ok()
            .flatten();
        let Some(source) = source else { return false };
        let Some((username, password)) = ask_credentials(&source.name, cx).await else {
            return false;
        };
        let credential = Credential { username, password };
        let url = source.url.clone();
        let kept = {
            let credential = credential.clone();
            cx.background_spawn(async move { store_credential(&url, &credential) }).await
        };
        if let Err(error) = kept {
            // Without the keyring the login still works for this session.
            cx.update(|window, cx| notify_error(error, window, cx)).ok();
        }
        this.update(cx, |this, _| {
            let name = credentials::variable_name(&source.name);
            this.dotnet =
                this.dotnet.clone().with_variable(name, credentials::variable_value(&credential));
        })
        .is_ok()
    }

    /// "Converter para gerenciamento central de pacotes...".
    pub(super) fn convert_to_central(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(solution) = self.solution_file(cx) else { return };
        let Some(editor) = self.editor().cloned() else { return };
        let dir = solution.parent().unwrap_or(&solution).to_path_buf();
        if CentralPackages::find(&dir).is_some() {
            return notify_error("A solução já usa gerenciamento central de pacotes.", window, cx);
        }
        let projects: Vec<PathBuf> = editor
            .read(cx)
            .solution()
            .projects()
            .into_iter()
            .filter(|p| p.exists && editor.read(cx).solution().is_loaded(&p.file))
            .map(|p| p.file.clone())
            .collect();
        let dotnet = self.dotnet.clone();
        cx.spawn_in(window, async move |this, cx| {
            let message = format!(
                "Cria Directory.Packages.props em {} com a versão mais alta de cada pacote e tira Version dos {} projetos. Se a restauração falhar, nada muda.",
                dir.display(),
                projects.len()
            );
            let choices = vec![
                Choice::new("Cancelar", Tone::Neutral, false),
                Choice::new("Converter", Tone::Primary, true),
            ];
            if ask("Gerenciamento central de pacotes", message, choices, cx).await != Some(true) {
                return;
            }
            let result = cx.background_spawn(async move { convert(&dotnet, &solution, &projects) }).await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(count) => {
                    if let Some(panel) = this.packages_panel(cx) {
                        let prerelease = panel.read(cx).prerelease();
                        this.load_solution_packages(&panel, prerelease, window, cx);
                    }
                    this.refresh_dependencies(cx);
                    let note = format!("Gerenciamento central ativo; {count} projetos ajustados");
                    editor.update(cx, |editor, cx| editor.set_note(note, cx));
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    fn change_package_source(
        &mut self,
        panel: &Entity<SolutionPackagesPanel>,
        config: PathBuf,
        change: SourceChange,
        cx: &mut Context<Self>,
    ) {
        let dotnet = self.dotnet.clone();
        let weak = panel.downgrade();
        let panel = panel.clone();
        cx.spawn(async move |this, cx| {
            let changed = cx
                .background_spawn(async move { sources::change_source(&dotnet, &config, &change) })
                .await;
            match changed {
                Ok(()) => {
                    this.update(cx, |this, cx| this.load_package_sources(&panel, cx)).ok();
                    weak.update(cx, |panel, cx| panel.set_message(None, cx)).ok();
                }
                Err(error) => {
                    weak.update(cx, |panel, cx| {
                        panel.set_message(Some(error.to_string().into()), cx)
                    })
                    .ok();
                }
            }
        })
        .detach();
    }
}
