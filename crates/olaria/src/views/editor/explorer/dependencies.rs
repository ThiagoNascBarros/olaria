//! The "Dependências" node of each project: virtual nodes built from what the project uses.

use std::path::{Path, PathBuf};

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{ActiveTheme as _, Icon, Sizable as _, tooltip::Tooltip, tree::TreeItem},
    div,
};
use olaria_core::dotnet::dependencies::{
    Dependencies, FrameworkDeps, PackageDep, PackageFlag, Warning,
};

use super::{ExplorerPanel, Node, NodeKind, builder::Builder};
use crate::{assets::AppIcon, theme::accents, views::editor::context_menu::TargetKind};

const NOT_RESTORED: &str = "Pacote não restaurado. Restaure os pacotes.";

/// What a dependency node carries besides its kind and path.
#[derive(Debug, Clone, Default)]
pub(super) struct Extra {
    pub name: Option<String>,
    pub tip: Option<SharedString>,
    pub warning: Option<Warning>,
    /// A transitive package: shown in gray.
    pub faded: bool,
}

impl Builder<'_> {
    /// "Dependências", first child of the project. `None` until the project was read, and while
    /// searching: the search only finds files.
    pub(super) fn dependencies(&mut self, parent: &SharedString) -> Option<TreeItem> {
        if self.shown.is_some() {
            return None;
        }
        let project = self.project.clone()?;
        let deps = self.dependencies.get(&project)?;
        let id = SharedString::from(format!("{parent}/dependencias"));
        let children = match (self.open(&id), &deps.frameworks[..]) {
            (false, _) => Vec::new(),
            (true, [single]) => self.framework(&id, single, deps),
            (true, many) => many
                .iter()
                .map(|framework| {
                    let child = SharedString::from(format!("{id}/{}", framework.moniker));
                    let items = match self.open(&child) {
                        true => self.framework(&child, framework, deps),
                        false => Vec::new(),
                    };
                    let extra = Extra { warning: framework_warning(framework, deps), ..default() };
                    let label = framework.moniker.clone();
                    self.dep(child, label, TargetKind::DependencyGroup, Path::new(""), extra, items)
                })
                .collect(),
        };
        let warning = deps.warning();
        let tip = (!deps.restored && deps.has_packages()).then(|| NOT_RESTORED.into());
        let extra = Extra { warning, tip, ..default() };
        let has_children = deps.frameworks.iter().any(|framework| !is_empty(framework));
        let item =
            self.dep(id, "Dependências", TargetKind::Dependencies, &project, extra, children);
        Some(item.folder(has_children))
    }

    fn open(&self, id: &SharedString) -> bool {
        self.expanded.contains(id)
    }

    /// The groups of one target framework, in the Visual Studio order; empty ones are left out.
    fn framework(
        &mut self,
        parent: &SharedString,
        framework: &FrameworkDeps,
        deps: &Dependencies,
    ) -> Vec<TreeItem> {
        let mut groups = Vec::new();
        let none = Path::new("");
        if !framework.analyzers.is_empty() {
            let id = SharedString::from(format!("{parent}/analisadores"));
            let items = match self.open(&id) {
                true => framework
                    .analyzers
                    .iter()
                    .map(|analyzer| {
                        let child = SharedString::from(format!("{id}/{}", analyzer.name));
                        let path = analyzer.path.as_deref().unwrap_or(none);
                        let tip = Some(format!("Do pacote {}", analyzer.package).into());
                        let extra = Extra { name: Some(analyzer.name.clone()), tip, ..default() };
                        let label = analyzer.name.clone();
                        self.dep(child, label, TargetKind::Analyzer, path, extra, Vec::new())
                    })
                    .collect(),
                false => Vec::new(),
            };
            groups.push(self.group(id, "Analisadores", TargetKind::DependencyGroup, None, items));
        }
        if !framework.frameworks.is_empty() {
            let id = SharedString::from(format!("{parent}/estruturas"));
            let items = match self.open(&id) {
                true => framework
                    .frameworks
                    .iter()
                    .map(|name| {
                        let child = SharedString::from(format!("{id}/{name}"));
                        let extra = Extra { name: Some(name.clone()), ..default() };
                        self.dep(child, name.clone(), TargetKind::Framework, none, extra, vec![])
                    })
                    .collect(),
                false => Vec::new(),
            };
            groups.push(self.group(id, "Estruturas", TargetKind::DependencyGroup, None, items));
        }
        if !framework.packages.is_empty() {
            let id = SharedString::from(format!("{parent}/pacotes"));
            let items = match self.open(&id) {
                true => {
                    framework.packages.iter().map(|package| self.package(&id, package, deps, false))
                }
                .collect(),
                false => Vec::new(),
            };
            let warning = framework_warning(framework, deps);
            groups.push(self.group(id, "Pacotes", TargetKind::Packages, warning, items));
        }
        if !framework.projects.is_empty() {
            let id = SharedString::from(format!("{parent}/projetos"));
            let items = match self.open(&id) {
                true => framework
                    .projects
                    .iter()
                    .map(|project| {
                        let child = SharedString::from(format!("{id}/{}", project.include));
                        let missing = !project.exists;
                        let extra = Extra {
                            name: Some(project.include.clone()),
                            tip: missing.then(|| "Projeto não encontrado.".into()),
                            warning: missing.then_some(Warning::Caution),
                            faded: false,
                        };
                        let (label, path) = (project.name.clone(), project.path.as_path());
                        self.dep(child, label, TargetKind::ProjectReference, path, extra, vec![])
                    })
                    .collect(),
                false => Vec::new(),
            };
            let warning = framework.projects.iter().any(|p| !p.exists).then_some(Warning::Caution);
            groups.push(self.group(id, "Projetos", TargetKind::Projects, warning, items));
        }
        if !framework.assemblies.is_empty() {
            let id = SharedString::from(format!("{parent}/assemblies"));
            let items = match self.open(&id) {
                true => framework
                    .assemblies
                    .iter()
                    .map(|assembly| {
                        let child = SharedString::from(format!("{id}/{}", assembly.include));
                        let path = assembly.path.as_deref().unwrap_or(none);
                        let extra = Extra { name: Some(assembly.include.clone()), ..default() };
                        let label = assembly.include.clone();
                        self.dep(child, label, TargetKind::Assembly, path, extra, Vec::new())
                    })
                    .collect(),
                false => Vec::new(),
            };
            groups.push(self.group(id, "Assemblies", TargetKind::DependencyGroup, None, items));
        }
        groups
    }

    fn group(
        &mut self,
        id: SharedString,
        label: &str,
        kind: TargetKind,
        warning: Option<Warning>,
        items: Vec<TreeItem>,
    ) -> TreeItem {
        let project = self.project.clone().unwrap_or_default();
        let extra = Extra { warning, ..default() };
        self.dep(id, label, kind, &project, extra, items).folder(true)
    }

    /// A package as "Id (versão)", with the packages it brings under it.
    fn package(
        &mut self,
        parent: &SharedString,
        package: &PackageDep,
        deps: &Dependencies,
        transitive: bool,
    ) -> TreeItem {
        let id = SharedString::from(format!("{parent}/{}", package.id));
        let children = match self.open(&id) {
            true => package
                .transitive
                .iter()
                .map(|child| self.package(&id, child, deps, true))
                .collect(),
            false => Vec::new(),
        };
        let label = match package.version() {
            "" => package.id.clone(),
            version => format!("{} ({version})", package.id),
        };
        let not_restored = !transitive && package.resolved.is_none() && !deps.restored;
        let mut tips: Vec<String> = package.flags.iter().map(PackageFlag::describe).collect();
        if not_restored {
            tips.push(NOT_RESTORED.into());
        }
        let warning = match not_restored {
            true => package.warning().max(Some(Warning::Caution)),
            false => package.warning(),
        };
        let extra = Extra {
            name: Some(package.id.clone()),
            tip: (!tips.is_empty()).then(|| tips.join("\n").into()),
            warning,
            faded: transitive,
        };
        let kind = match transitive {
            true => TargetKind::TransitivePackage,
            false => TargetKind::Package,
        };
        let project = self.project.clone().unwrap_or_default();
        let has_children = !package.transitive.is_empty();
        self.dep(id, label, kind, &project, extra, children).folder(has_children)
    }

    fn dep(
        &mut self,
        id: SharedString,
        label: impl Into<SharedString>,
        kind: TargetKind,
        path: &Path,
        extra: Extra,
        children: Vec<TreeItem>,
    ) -> TreeItem {
        let item = self.item(id.clone(), label, NodeKind::Dependency(kind), path, children);
        if let Some(node) = self.nodes.get_mut(&id) {
            node.extra = extra;
        }
        item.folder(false)
    }
}

fn default() -> Extra {
    Extra::default()
}

fn is_empty(framework: &FrameworkDeps) -> bool {
    framework.analyzers.is_empty()
        && framework.frameworks.is_empty()
        && framework.packages.is_empty()
        && framework.projects.is_empty()
        && framework.assemblies.is_empty()
}

/// Worst warning of the packages of one framework that goes up the tree (not "outdated").
fn framework_warning(framework: &FrameworkDeps, deps: &Dependencies) -> Option<Warning> {
    let restore = (!deps.restored && !framework.packages.is_empty()).then_some(Warning::Caution);
    framework
        .packages
        .iter()
        .filter_map(PackageDep::warning)
        .filter(|warning| *warning > Warning::Info)
        .chain(restore)
        .max()
}

/// The warning icon after a node's name, with its hint.
pub(super) fn badge(node: &Node, index: usize, cx: &App) -> Option<AnyElement> {
    let warning = node.extra.warning?;
    let (icon, color) = match warning {
        Warning::Info => (AppIcon::ArrowUp, accents(cx).blue),
        Warning::Caution => (AppIcon::Warning, accents(cx).amber),
        Warning::Severe => (AppIcon::Warning, cx.theme().danger),
    };
    let tip = node.extra.tip.clone();
    let label = match warning {
        Warning::Info => "Atualização disponível",
        Warning::Caution => "Aviso",
        Warning::Severe => "Problema grave",
    };
    let badge = div()
        .id(("aviso", index))
        .aria_label(SharedString::from(label))
        .test_support()
        .child(Icon::new(icon).xsmall().text_color(color));
    Some(
        match tip {
            Some(tip) => {
                badge.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            }
            None => badge,
        }
        .into_any_element(),
    )
}

impl ExplorerPanel {
    /// What `project` uses, for its "Dependências" node. The nodes keep their place and open state.
    pub fn set_dependencies(
        &mut self,
        project: PathBuf,
        dependencies: Dependencies,
        cx: &mut Context<Self>,
    ) {
        if self.dependencies.get(&project) != Some(&dependencies) {
            self.dependencies.insert(project, dependencies);
            self.rebuild(cx);
        }
    }

    pub fn dependencies_of(&self, project: &Path) -> Option<&Dependencies> {
        self.dependencies.get(project)
    }

    /// "Ir para o projeto": selects the project node itself, not a reference to it.
    pub(super) fn select_project(&mut self, project: &Path, cx: &mut Context<Self>) {
        let found = self
            .nodes
            .iter()
            .find(|(_, node)| node.kind == NodeKind::Project && node.path == project)
            .map(|(id, _)| id.clone());
        let Some(id) = found else { return };
        self.tree.update(cx, |tree, cx| {
            let index = tree.index_of(&id);
            tree.set_selected_index(index, cx);
        });
        cx.notify();
    }

    /// The hints of the nodes the tree shows, by label, for tests.
    pub fn hints(&self, cx: &App) -> Vec<(String, String)> {
        let tree = self.tree.read(cx);
        (0..)
            .map_while(|index| tree.entry(index))
            .filter_map(|entry| {
                let node = self.nodes.get(&entry.item().id)?;
                Some((entry.item().label.to_string(), node.extra.tip.as_ref()?.to_string()))
            })
            .collect()
    }
}

impl ExplorerPanel {
    pub fn show_unloaded(&self) -> bool {
        self.show_unloaded
    }

    /// "Mostrar projetos descarregados" of a solution filter.
    pub fn set_show_unloaded(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_unloaded != show {
            self.show_unloaded = show;
            self.rebuild(cx);
        }
    }
}
