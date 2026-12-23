//! "NuGet - Solução": the packages of every project, as Visual Studio's "Gerenciar Pacotes NuGet
//! para a Solução" shows them. Procurar, Instalados, Atualizações and Consolidar on the left; the
//! projects of the selected package on the right. The workspace reads and writes everything.

mod detail;
mod render;
mod sources;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, SharedString,
    Styled as _, Subscription, Window,
    component::{
        Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{InputEvent, InputState},
    },
    div,
};
use olaria_core::dotnet::{
    nuget::{
        PackageSummary,
        central::CentralPackages,
        plan::PackageChange,
        solution::{self, SolutionPackageRow},
        sources::{PackageSource, SourceChange},
    },
    solution::Project,
};

use crate::{assets::AppIcon, theme::ui};

pub const TITLE: &str = "NuGet - Solução";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolutionTab {
    Browse,
    Installed,
    Updates,
    Consolidate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SolutionPackagesEvent {
    /// Search the sources; `None` source: all of them.
    Search {
        text: String,
        source: Option<String>,
        prerelease: bool,
    },
    /// Read the projects' packages again.
    Refresh {
        prerelease: bool,
    },
    /// Install, update, consolidate or uninstall: the workspace shows the preview first.
    Apply(Vec<PackageChange>),
    ConvertToCentral,
    ChangeSource {
        config: PathBuf,
        change: SourceChange,
    },
    CloseRequested,
}

pub struct SolutionPackagesPanel {
    solution_name: String,
    projects: Vec<Project>,
    rows: Vec<SolutionPackageRow>,
    central: Option<CentralPackages>,
    found: Vec<PackageSummary>,
    tab: SolutionTab,
    query: Entity<InputState>,
    prerelease: bool,
    /// The package shown on the right, by id.
    selected: Option<String>,
    /// Packages marked on "Atualizações".
    marked: BTreeSet<String>,
    /// Projects marked on the right.
    checked: BTreeSet<PathBuf>,
    /// The version the right side installs.
    version: Option<String>,
    sources: Vec<PackageSource>,
    /// The "Fonte" list: `None` is "Todas".
    source: Option<String>,
    showing_sources: bool,
    source_name: Entity<InputState>,
    source_url: Entity<InputState>,
    /// The user's `nuget.config`, where new sources go.
    user_config: PathBuf,
    loading: bool,
    searching: bool,
    busy: bool,
    message: Option<SharedString>,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<SolutionPackagesEvent> for SolutionPackagesPanel {}
impl EventEmitter<PanelEvent> for SolutionPackagesPanel {}

impl SolutionPackagesPanel {
    pub fn new(
        solution_name: String,
        projects: Vec<Project>,
        user_config: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Pesquisar (Ctrl+L)"));
        let subscription = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Change) {
                this.search(cx);
            }
        });
        let source_name = cx.new(|cx| InputState::new(window, cx).placeholder("Nome"));
        let source_url =
            cx.new(|cx| InputState::new(window, cx).placeholder("Origem (URL ou pasta)"));
        Self {
            solution_name,
            projects,
            rows: Vec::new(),
            central: None,
            found: Vec::new(),
            tab: SolutionTab::Installed,
            query,
            prerelease: false,
            selected: None,
            marked: BTreeSet::new(),
            checked: BTreeSet::new(),
            version: None,
            sources: Vec::new(),
            source: None,
            showing_sources: false,
            source_name,
            source_url,
            user_config,
            loading: true,
            searching: false,
            busy: false,
            message: None,
            focus_handle: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    pub fn set_packages(
        &mut self,
        rows: Vec<SolutionPackageRow>,
        central: Option<CentralPackages>,
        cx: &mut Context<Self>,
    ) {
        self.rows = rows;
        self.central = central;
        self.loading = false;
        self.marked.retain(|id| self.rows.iter().any(|row| row.id == *id && row.has_update()));
        if self.tab == SolutionTab::Consolidate && self.central.is_some() {
            self.tab = SolutionTab::Installed;
        }
        let selected = self.selected.clone();
        self.select(selected, cx);
    }

    pub fn set_found(&mut self, found: Vec<PackageSummary>, cx: &mut Context<Self>) {
        self.searching = false;
        self.message = found.is_empty().then(|| "Nenhum pacote encontrado.".into());
        self.found = found;
        cx.notify();
    }

    pub fn set_sources(&mut self, sources: Vec<PackageSource>, cx: &mut Context<Self>) {
        if let Some(name) = &self.source
            && !sources.iter().any(|source| source.name == *name && source.enabled)
        {
            self.source = None;
        }
        self.sources = sources;
        cx.notify();
    }

    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        cx.notify();
    }

    pub fn set_message(&mut self, message: Option<SharedString>, cx: &mut Context<Self>) {
        self.message = message;
        self.searching = false;
        cx.notify();
    }

    pub fn rows(&self) -> &[SolutionPackageRow] {
        &self.rows
    }

    pub fn is_central(&self) -> bool {
        self.central.is_some()
    }

    pub fn central(&self) -> Option<&CentralPackages> {
        self.central.as_ref()
    }

    pub fn sources(&self) -> &[PackageSource] {
        &self.sources
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    pub fn prerelease(&self) -> bool {
        self.prerelease
    }

    pub fn tab(&self) -> SolutionTab {
        self.tab
    }

    pub fn set_tab(&mut self, tab: SolutionTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.showing_sources = false;
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value().trim().to_owned();
        if self.tab != SolutionTab::Browse {
            // The other tabs filter what is listed.
            return cx.notify();
        }
        if text.is_empty() {
            self.found.clear();
            self.message = None;
            return cx.notify();
        }
        self.searching = true;
        let event = SolutionPackagesEvent::Search {
            text,
            source: self.source.clone(),
            prerelease: self.prerelease,
        };
        cx.emit(event);
        cx.notify();
    }

    /// Shows `id` on the right: its projects are checked as Visual Studio does on each tab.
    fn select(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.selected = id;
        let row = self.selected_row().cloned();
        let found = self.selected.as_ref().and_then(|id| self.found.iter().find(|p| p.id == *id));
        self.version = match (&row, self.tab) {
            (Some(row), SolutionTab::Consolidate) => row.highest().map(str::to_owned),
            (Some(row), _) => row.latest.clone().or_else(|| row.highest().map(str::to_owned)),
            (None, _) => found.map(|package| package.version.clone()),
        };
        self.checked = match (&row, self.tab) {
            (Some(row), SolutionTab::Consolidate) => {
                let target = self.version.clone().unwrap_or_default();
                row.per_project
                    .iter()
                    .filter(|(_, v)| **v != target)
                    .map(|(p, _)| p.clone())
                    .collect()
            }
            (Some(row), SolutionTab::Updates) => row.per_project.keys().cloned().collect(),
            _ => BTreeSet::new(),
        };
        cx.notify();
    }

    fn selected_row(&self) -> Option<&SolutionPackageRow> {
        let id = self.selected.as_ref()?;
        self.rows.iter().find(|row| row.id.eq_ignore_ascii_case(id))
    }

    /// Rows of the active tab, filtered by the search text.
    fn listed(&self, cx: &App) -> Vec<SolutionPackageRow> {
        let text = self.query.read(cx).value().trim().to_lowercase();
        let rows: Vec<&SolutionPackageRow> = match self.tab {
            SolutionTab::Browse => Vec::new(),
            SolutionTab::Installed => self.rows.iter().collect(),
            SolutionTab::Updates => solution::updates(&self.rows),
            SolutionTab::Consolidate => solution::to_consolidate(&self.rows),
        };
        rows.into_iter().filter(|row| row.id.to_lowercase().contains(&text)).cloned().collect()
    }

    /// The changes of the right side's button for the checked projects.
    fn changes_for(&self, install: bool) -> Vec<PackageChange> {
        let Some(id) = self.selected.clone() else { return Vec::new() };
        let row = self.selected_row();
        let from = |project: &Path| row.and_then(|row| row.per_project.get(project).cloned());
        self.checked
            .iter()
            .map(|project| PackageChange {
                project: project.clone(),
                id: row.map_or(id.clone(), |row| row.id.clone()),
                from: from(project),
                to: if install { self.version.clone() } else { None },
            })
            .filter(|change| change.from != change.to && (install || change.from.is_some()))
            .collect()
    }

    /// "Atualizar" of the "Atualizações" tab: every marked package in every project behind.
    fn update_marked(&self) -> Vec<PackageChange> {
        let marked = self.rows.iter().filter(|row| self.marked.contains(&row.id));
        marked
            .flat_map(|row| {
                let latest = row.latest.clone();
                row.per_project.iter().filter_map(move |(project, version)| {
                    let to = latest.clone()?;
                    (solution::compare(version, &to).is_lt()).then(|| PackageChange {
                        project: project.clone(),
                        id: row.id.clone(),
                        from: Some(version.clone()),
                        to: Some(to),
                    })
                })
            })
            .collect()
    }
}

impl SolutionPackagesPanel {
    /// Not in the middle of a change.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            cx.emit(SolutionPackagesEvent::CloseRequested);
        }
    }
}

impl BasePanel for SolutionPackagesPanel {
    fn panel_name(&self) -> &'static str {
        "solution-packages"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for SolutionPackagesPanel {
    /// The name on the document tab bar, which draws its own tabs.
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(format!("{TITLE}: {}", self.solution_name).into())
    }

    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = format!("{TITLE}: {}", self.solution_name);
        h_flex().gap_1p5().child(title).child(
            div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                Button::new("close-solution-packages")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                    .accessibility_label("Fechar NuGet da solução")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.close(cx);
                    })),
            ),
        )
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for SolutionPackagesPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl super::EditorView {
    pub fn solution_packages(&self) -> Option<&Entity<SolutionPackagesPanel>> {
        self.solution_packages.as_ref().map(|(panel, _)| panel)
    }

    /// Shows the "NuGet - Solução" tab; `true` when it was just created.
    pub fn show_solution_packages(
        &mut self,
        user_config: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<SolutionPackagesPanel>, bool) {
        use gpui_kit::component::dock::{DockPlacement, panel_handle};
        if let Some((panel, _)) = &self.solution_packages {
            let panel = panel.clone();
            self.show_panel(&panel, DockPlacement::Center, window, cx);
            return (panel, false);
        }
        let name = self.solution.name.clone();
        let projects = self
            .solution
            .projects()
            .into_iter()
            .filter(|project| project.exists && self.solution.is_loaded(&project.file));
        let projects = projects.cloned().collect();
        let panel =
            cx.new(|cx| SolutionPackagesPanel::new(name, projects, user_config, window, cx));
        let subscription = cx.subscribe_in(
            &panel,
            window,
            |this, panel, event: &SolutionPackagesEvent, window, cx| match event {
                SolutionPackagesEvent::CloseRequested => {
                    this.solution_packages = None;
                    this.dock.update(cx, |dock, cx| dock.remove_panel(panel.clone(), window, cx));
                }
                event => cx.emit(super::EditorEvent::SolutionPackages(event.clone())),
            },
        );
        self.solution_packages = Some((panel.clone(), subscription));
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(panel.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
        });
        self.show_panel(&panel, DockPlacement::Center, window, cx);
        (panel, true)
    }
}
