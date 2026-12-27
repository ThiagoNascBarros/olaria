//! Right-click menu model of the "Soluções" tree: a pure function, testable without a window.
//!
//! Every command of the context menu already exists here. Each feature that implements one turns
//! it on in [`Ready`]; a command that is not ready never shows up.

use std::path::PathBuf;

use olaria_core::dotnet::solution::SolutionKind;

use crate::assets::AppIcon;

/// Which node the user clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    Solution,
    SolutionFolder,
    Project,
    MissingProject,
    /// A project that is in the solution but not loaded.
    UnloadedProject,
    Folder,
    File,
    /// The "Dependências" node of a project.
    Dependencies,
    /// "Pacotes", under "Dependências".
    Packages,
    /// "Projetos", under "Dependências".
    Projects,
    /// "Analisadores", "Estruturas", "Assemblies" or a target framework (`net10.0`).
    DependencyGroup,
    /// A package the project asks for.
    Package,
    /// A package another package brings.
    TransitivePackage,
    /// A project the project references.
    ProjectReference,
    Assembly,
    /// A shared framework, such as `Microsoft.NETCore.App`.
    Framework,
    Analyzer,
}

impl TargetKind {
    /// A node made from the project's dependencies, not from a file on disk.
    pub fn is_dependency(self) -> bool {
        !matches!(
            self,
            Self::Solution
                | Self::SolutionFolder
                | Self::Project
                | Self::MissingProject
                | Self::UnloadedProject
                | Self::Folder
                | Self::File
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub kind: TargetKind,
    /// File or folder of the node. For a project, the `.csproj`. For a solution folder, the names of
    /// the folders from the solution down, as a relative path (`Fontes/Testes`).
    pub path: PathBuf,
    /// Project that contains the node, if any. Used for the namespace and for "Adicionar".
    pub project: Option<PathBuf>,
    /// For a dependency: the package id, or the `Include` of a reference as the file has it.
    pub name: Option<String>,
}

/// Every menu command, including the ones that do not work yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExplorerCommand {
    Open,
    NewItem,
    NewFolder,
    NewSolutionFolder,
    NewProject,
    ExistingProject,
    Rename,
    Delete,
    Copy,
    Cut,
    Paste,
    CopyFullPath,
    OpenInFileManager,
    OpenInTerminal,
    Build,
    Rebuild,
    Clean,
    Publish,
    RestorePackages,
    ManagePackages,
    ManageUserSecrets,
    EditProjectFile,
    SetAsStartup,
    ConfigureStartup,
    RemoveFromSolution,
    RenameSolution,
    Properties,
    ScopeToThis,
    AddProjectReference,
    AddAssemblyReference,
    UpdatePackage,
    UpdateAllPackages,
    RemoveReference,
    OpenOnNuget,
    InstallAsDirect,
    GoToProject,
    UnloadProject,
    UnloadOthers,
    ReloadProject,
    SaveAsFilter,
    ShowUnloaded,
    HideUnloaded,
    ManageSolutionPackages,
    ConvertToCentral,
    CompareWith,
    CleanUp,
    NewEditorConfig,
    ViewHistory,
    AddDockerSupport,
    AddOrchestratorSupport,
}

impl ExplorerCommand {
    pub const ALL: [Self; 50] = [
        Self::Open,
        Self::NewItem,
        Self::NewFolder,
        Self::NewSolutionFolder,
        Self::NewProject,
        Self::ExistingProject,
        Self::Rename,
        Self::Delete,
        Self::Copy,
        Self::Cut,
        Self::Paste,
        Self::CopyFullPath,
        Self::OpenInFileManager,
        Self::OpenInTerminal,
        Self::Build,
        Self::Rebuild,
        Self::Clean,
        Self::Publish,
        Self::RestorePackages,
        Self::ManagePackages,
        Self::ManageUserSecrets,
        Self::EditProjectFile,
        Self::SetAsStartup,
        Self::ConfigureStartup,
        Self::RemoveFromSolution,
        Self::RenameSolution,
        Self::Properties,
        Self::ScopeToThis,
        Self::AddProjectReference,
        Self::AddAssemblyReference,
        Self::UpdatePackage,
        Self::UpdateAllPackages,
        Self::RemoveReference,
        Self::OpenOnNuget,
        Self::InstallAsDirect,
        Self::GoToProject,
        Self::UnloadProject,
        Self::UnloadOthers,
        Self::ReloadProject,
        Self::SaveAsFilter,
        Self::ShowUnloaded,
        Self::HideUnloaded,
        Self::ManageSolutionPackages,
        Self::ConvertToCentral,
        Self::CompareWith,
        Self::CleanUp,
        Self::NewEditorConfig,
        Self::ViewHistory,
        Self::AddDockerSupport,
        Self::AddOrchestratorSupport,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Abrir",
            Self::NewItem => "Novo item...",
            Self::NewFolder => "Nova pasta",
            Self::NewSolutionFolder => "Nova pasta de solução",
            Self::NewProject => "Novo projeto...",
            Self::ExistingProject => "Projeto existente...",
            Self::Rename | Self::RenameSolution => "Renomear",
            Self::Delete => "Excluir",
            Self::Copy => "Copiar",
            Self::Cut => "Recortar",
            Self::Paste => "Colar",
            Self::CopyFullPath => "Copiar caminho completo",
            Self::CompareWith => "Comparar com...",
            Self::CleanUp => "Executar Limpeza de Código",
            Self::NewEditorConfig => "Novo EditorConfig",
            Self::ViewHistory => "Exibir histórico",
            Self::AddDockerSupport => "Suporte ao Docker",
            Self::AddOrchestratorSupport => "Suporte do Orquestrador de Contêineres",
            Self::OpenInFileManager => "Abrir pasta no gerenciador de arquivos",
            Self::OpenInTerminal => "Abrir no terminal",
            Self::Build => "Compilar",
            Self::Rebuild => "Recompilar",
            Self::Clean => "Limpar",
            Self::Publish => "Publicar...",
            Self::RestorePackages => "Restaurar pacotes NuGet",
            Self::ManagePackages => "Gerenciar pacotes NuGet...",
            Self::ManageUserSecrets => "Gerenciar Segredos do Usuário",
            Self::EditProjectFile => "Editar arquivo de projeto",
            Self::SetAsStartup => "Definir como projeto de inicialização",
            Self::ConfigureStartup => "Configurar projetos de inicialização...",
            Self::RemoveFromSolution => "Remover da solução",
            Self::Properties => "Propriedades",
            Self::ScopeToThis => "Escopo para este",
            Self::AddProjectReference => "Adicionar Referência de Projeto...",
            Self::AddAssemblyReference => "Adicionar Referência de Assembly...",
            Self::UpdatePackage => "Atualizar...",
            Self::UpdateAllPackages => "Atualizar todos",
            Self::RemoveReference => "Remover",
            Self::OpenOnNuget => "Abrir no nuget.org",
            Self::InstallAsDirect => "Instalar como dependência direta",
            Self::GoToProject => "Ir para o projeto",
            Self::UnloadProject => "Descarregar projeto",
            Self::UnloadOthers => "Descarregar projetos não relacionados",
            Self::ReloadProject => "Recarregar projeto",
            Self::SaveAsFilter => "Salvar como filtro de solução...",
            Self::ShowUnloaded => "Mostrar projetos descarregados",
            Self::HideUnloaded => "Ocultar projetos descarregados",
            Self::ManageSolutionPackages => "Gerenciar pacotes NuGet para a solução...",
            Self::ConvertToCentral => "Converter para gerenciamento central de pacotes...",
        }
    }

    pub fn icon(self) -> AppIcon {
        match self {
            Self::Open => AppIcon::DocumentText,
            Self::NewItem => AppIcon::DocumentAdd,
            Self::NewFolder | Self::NewSolutionFolder => AppIcon::Folder,
            Self::NewProject | Self::ExistingProject | Self::EditProjectFile => AppIcon::Project,
            Self::Rename | Self::RenameSolution => AppIcon::Rename,
            Self::Delete => AppIcon::Delete,
            Self::Copy => AppIcon::Copy,
            Self::Cut => AppIcon::Cut,
            Self::Paste => AppIcon::Paste,
            Self::CopyFullPath => AppIcon::Link,
            Self::CompareWith => AppIcon::Compare,
            Self::OpenInFileManager => AppIcon::FolderOpen,
            Self::OpenInTerminal => AppIcon::Console,
            Self::Build => AppIcon::Wrench,
            Self::Rebuild => AppIcon::Refresh,
            Self::Clean | Self::CleanUp => AppIcon::Broom,
            Self::Publish => AppIcon::CloudArrowUp,
            Self::ManageUserSecrets => AppIcon::PersonKey,
            Self::NewEditorConfig => AppIcon::DocumentSettings,
            Self::ViewHistory => AppIcon::History,
            Self::AddDockerSupport | Self::AddOrchestratorSupport => AppIcon::Box,
            Self::RestorePackages => AppIcon::ArrowDown,
            Self::ManagePackages | Self::ManageSolutionPackages | Self::ConvertToCentral => {
                AppIcon::Cube
            }
            Self::SetAsStartup => AppIcon::Play,
            Self::ConfigureStartup => AppIcon::PlayCircle,
            Self::RemoveFromSolution => AppIcon::Dismiss,
            Self::Properties => AppIcon::Settings,
            Self::ScopeToThis => AppIcon::Layer,
            Self::AddProjectReference | Self::GoToProject => AppIcon::Project,
            Self::AddAssemblyReference => AppIcon::Library,
            Self::UpdatePackage | Self::UpdateAllPackages => AppIcon::ArrowUp,
            Self::RemoveReference => AppIcon::Delete,
            Self::OpenOnNuget => AppIcon::Globe,
            Self::InstallAsDirect => AppIcon::Pin,
            Self::UnloadProject | Self::UnloadOthers => AppIcon::Subtract,
            Self::ReloadProject => AppIcon::Refresh,
            Self::SaveAsFilter => AppIcon::Filter,
            Self::ShowUnloaded | Self::HideUnloaded => AppIcon::ShowAll,
        }
    }

    fn bit(self) -> u64 {
        1 << self as u64
    }
}

/// Which commands already work. Each feature turns its own on in phase 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ready(u64);

impl Ready {
    /// What OLARIA-011 delivers: only "Abrir".
    pub fn only_open() -> Self {
        Self(ExplorerCommand::Open.bit())
    }

    /// What works in this version. Each feature adds its commands here in phase 3.
    pub fn shipped() -> Self {
        Self::only_open()
            .with(ExplorerCommand::NewItem)
            .with(ExplorerCommand::NewFolder)
            .with(ExplorerCommand::NewSolutionFolder)
            .with(ExplorerCommand::Rename)
            .with(ExplorerCommand::Delete)
            .with(ExplorerCommand::Cut)
            .with(ExplorerCommand::Copy)
            .with(ExplorerCommand::Paste)
            .with(ExplorerCommand::CopyFullPath)
            .with(ExplorerCommand::OpenInFileManager)
            .with(ExplorerCommand::OpenInTerminal)
            .with(ExplorerCommand::Build)
            .with(ExplorerCommand::Rebuild)
            .with(ExplorerCommand::Clean)
            .with(ExplorerCommand::Publish)
            .with(ExplorerCommand::ManageUserSecrets)
            .with(ExplorerCommand::RestorePackages)
            .with(ExplorerCommand::ManagePackages)
            .with(ExplorerCommand::EditProjectFile)
            .with(ExplorerCommand::RenameSolution)
            .with(ExplorerCommand::NewProject)
            .with(ExplorerCommand::ExistingProject)
            .with(ExplorerCommand::RemoveFromSolution)
            .with(ExplorerCommand::SetAsStartup)
            .with(ExplorerCommand::ConfigureStartup)
            .with(ExplorerCommand::Properties)
            .with(ExplorerCommand::ScopeToThis)
            .with(ExplorerCommand::AddProjectReference)
            .with(ExplorerCommand::AddAssemblyReference)
            .with(ExplorerCommand::UpdatePackage)
            .with(ExplorerCommand::UpdateAllPackages)
            .with(ExplorerCommand::RemoveReference)
            .with(ExplorerCommand::OpenOnNuget)
            .with(ExplorerCommand::InstallAsDirect)
            .with(ExplorerCommand::GoToProject)
            .with(ExplorerCommand::UnloadProject)
            .with(ExplorerCommand::UnloadOthers)
            .with(ExplorerCommand::ReloadProject)
            .with(ExplorerCommand::SaveAsFilter)
            .with(ExplorerCommand::ShowUnloaded)
            .with(ExplorerCommand::HideUnloaded)
            .with(ExplorerCommand::ManageSolutionPackages)
            .with(ExplorerCommand::ConvertToCentral)
            .with(ExplorerCommand::CompareWith)
            .with(ExplorerCommand::CleanUp)
            .with(ExplorerCommand::NewEditorConfig)
            .with(ExplorerCommand::ViewHistory)
            .with(ExplorerCommand::AddDockerSupport)
            .with(ExplorerCommand::AddOrchestratorSupport)
    }

    pub fn all() -> Self {
        Self(ExplorerCommand::ALL.iter().fold(0, |bits, command| bits | command.bit()))
    }

    pub fn with(self, command: ExplorerCommand) -> Self {
        Self(self.0 | command.bit())
    }

    pub fn is(self, command: ExplorerCommand) -> bool {
        self.0 & command.bit() != 0
    }
}

impl Default for Ready {
    fn default() -> Self {
        Self::shipped()
    }
}

/// What changes the menu besides the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuContext {
    pub ready: Ready,
    /// Something was copied or cut, so "Colar" has something to paste.
    pub has_clipboard: bool,
    pub solution_kind: SolutionKind,
    /// The clicked project is already the startup project.
    pub is_startup: bool,
    /// A build or a program is running: no other build starts.
    pub is_busy: bool,
    /// The clicked project can be started: an executable.
    pub is_runnable: bool,
    /// Opened from a solution filter (`.slnf`), and whether its unloaded projects show.
    pub filter: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuItem {
    Command { command: ExplorerCommand, label: &'static str, icon: AppIcon, enabled: bool },
    Submenu { label: &'static str, icon: AppIcon, items: Vec<MenuItem> },
    Separator,
}

/// The menu of a node, in the Visual Studio order, without the commands that are not ready.
pub fn menu_for(target: &Target, ctx: &MenuContext) -> Vec<MenuItem> {
    use ExplorerCommand::*;
    use MenuItem::Separator;

    let command = |command: ExplorerCommand| {
        let enabled = match command {
            Paste => ctx.has_clipboard,
            SetAsStartup => !ctx.is_startup,
            Build | Rebuild | Clean | Publish | CleanUp | RestorePackages | UpdateAllPackages
            | InstallAsDirect => !ctx.is_busy,
            _ => true,
        };
        MenuItem::Command { command, label: command.label(), icon: command.icon(), enabled }
    };
    let commands = |list: &[ExplorerCommand]| list.iter().copied().map(command).collect::<Vec<_>>();
    let add = |list: &[ExplorerCommand]| MenuItem::Submenu {
        label: "Adicionar",
        icon: AppIcon::Add,
        items: commands(list),
    };
    let analyze = || {
        let (label, icon) = ("Analisar e Limpar Código", AppIcon::Broom);
        vec![MenuItem::Submenu { label, icon, items: commands(&[CleanUp]) }]
    };
    let groups: Vec<Vec<MenuItem>> = match effective_kind(target.kind, ctx.solution_kind) {
        TargetKind::Solution => vec![
            commands(&[Build, Rebuild, Clean]),
            analyze(),
            commands(&[RestorePackages, ManageSolutionPackages, ConvertToCentral]),
            commands(&[ConfigureStartup]),
            match ctx.filter {
                Some(true) => commands(&[SaveAsFilter, HideUnloaded]),
                Some(false) => commands(&[SaveAsFilter, ShowUnloaded]),
                None => commands(&[SaveAsFilter]),
            },
            vec![add(&[NewProject, ExistingProject, NewSolutionFolder, NewEditorConfig])],
            commands(&[Paste, RenameSolution]),
            commands(&[CopyFullPath, OpenInFileManager, OpenInTerminal]),
        ],
        TargetKind::SolutionFolder => {
            vec![vec![add(&[NewProject, ExistingProject, NewSolutionFolder])]]
        }
        TargetKind::Project => {
            // A standalone project has no solution around it: no startup and nothing to remove.
            let in_solution = ctx.solution_kind == SolutionKind::Solution;
            vec![
                commands(&[Build, Rebuild, Clean, Publish]),
                analyze(),
                commands(&[ScopeToThis]),
                vec![add(&[
                    NewItem,
                    NewFolder,
                    NewEditorConfig,
                    AddDockerSupport,
                    AddOrchestratorSupport,
                ])],
                commands(&[ManagePackages, ManageUserSecrets]),
                match in_solution && ctx.is_runnable {
                    true => commands(&[SetAsStartup, EditProjectFile]),
                    false => commands(&[EditProjectFile]),
                },
                match in_solution {
                    true => commands(&[Paste, RemoveFromSolution]),
                    false => commands(&[Paste]),
                },
                match in_solution {
                    true => commands(&[UnloadProject, UnloadOthers]),
                    false => Vec::new(),
                },
                commands(&[CopyFullPath, OpenInFileManager, OpenInTerminal]),
                commands(&[Properties]),
            ]
        }
        TargetKind::UnloadedProject => vec![
            commands(&[ReloadProject]),
            commands(&[EditProjectFile, RemoveFromSolution]),
            commands(&[CopyFullPath]),
        ],
        TargetKind::MissingProject => {
            vec![commands(&[RemoveFromSolution]), commands(&[CopyFullPath])]
        }
        TargetKind::Folder => vec![
            vec![add(&[NewItem, NewFolder, NewEditorConfig])],
            commands(&[ScopeToThis]),
            commands(&[Cut, Copy, Paste, Delete, Rename]),
            commands(&[ViewHistory]),
            commands(&[CopyFullPath, OpenInFileManager, OpenInTerminal]),
        ],
        TargetKind::File => vec![
            commands(&[Open]),
            commands(&[Cut, Copy, Paste, Delete, Rename]),
            commands(&[ViewHistory]),
            commands(&[CopyFullPath, CompareWith, OpenInFileManager]),
        ],
        // The dependency nodes are not files: nothing to rename, copy or delete.
        TargetKind::Dependencies => vec![
            commands(&[AddProjectReference, AddAssemblyReference, ManagePackages]),
            commands(&[RestorePackages]),
        ],
        TargetKind::Packages => vec![commands(&[ManagePackages, UpdateAllPackages])],
        TargetKind::Projects => vec![commands(&[AddProjectReference])],
        TargetKind::Package => {
            vec![commands(&[UpdatePackage, RemoveReference]), commands(&[OpenOnNuget])]
        }
        TargetKind::TransitivePackage => vec![commands(&[InstallAsDirect, OpenOnNuget])],
        TargetKind::ProjectReference => vec![commands(&[GoToProject, RemoveReference])],
        TargetKind::Assembly => vec![commands(&[RemoveReference, CopyFullPath])],
        TargetKind::Framework | TargetKind::Analyzer => match target.path.as_os_str().is_empty() {
            true => Vec::new(),
            false => vec![commands(&[CopyFullPath])],
        },
        TargetKind::DependencyGroup => Vec::new(),
    };
    let items = groups.into_iter().flat_map(|group| [vec![Separator], group]).flatten().collect();
    prune(items, ctx.ready)
}

/// A folder opened as a solution has no `.sln` behind its root: it gets the folder menu.
fn effective_kind(kind: TargetKind, solution_kind: SolutionKind) -> TargetKind {
    match (kind, solution_kind) {
        (TargetKind::Solution, SolutionKind::Folder) => TargetKind::Folder,
        _ => kind,
    }
}

/// Removes commands that are not ready, empty submenus and repeated, leading or trailing
/// separators.
pub fn prune(items: Vec<MenuItem>, ready: Ready) -> Vec<MenuItem> {
    let mut pruned: Vec<MenuItem> = Vec::with_capacity(items.len());
    for item in items {
        let item = match item {
            MenuItem::Command { command, .. } if !ready.is(command) => continue,
            MenuItem::Submenu { label, icon, items } => {
                let items = prune(items, ready);
                if items.is_empty() {
                    continue;
                }
                MenuItem::Submenu { label, icon, items }
            }
            MenuItem::Separator
                if pruned.last().is_none_or(|last| *last == MenuItem::Separator) =>
            {
                continue;
            }
            item => item,
        };
        pruned.push(item);
    }
    if pruned.last() == Some(&MenuItem::Separator) {
        pruned.pop();
    }
    pruned
}

#[cfg(test)]
mod tests;
