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
    Folder,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub kind: TargetKind,
    /// File or folder of the node. For a project, the `.csproj`. For a solution folder, the names of
    /// the folders from the solution down, as a relative path (`Fontes/Testes`).
    pub path: PathBuf,
    /// Project that contains the node, if any. Used for the namespace and for "Adicionar".
    pub project: Option<PathBuf>,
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
    RestorePackages,
    ManagePackages,
    EditProjectFile,
    SetAsStartup,
    ConfigureStartup,
    RemoveFromSolution,
    RenameSolution,
    Properties,
    ScopeToThis,
}

impl ExplorerCommand {
    pub const ALL: [Self; 26] = [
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
        Self::RestorePackages,
        Self::ManagePackages,
        Self::EditProjectFile,
        Self::SetAsStartup,
        Self::ConfigureStartup,
        Self::RemoveFromSolution,
        Self::RenameSolution,
        Self::Properties,
        Self::ScopeToThis,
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
            Self::OpenInFileManager => "Abrir pasta no gerenciador de arquivos",
            Self::OpenInTerminal => "Abrir no terminal",
            Self::Build => "Compilar",
            Self::Rebuild => "Recompilar",
            Self::Clean => "Limpar",
            Self::RestorePackages => "Restaurar pacotes NuGet",
            Self::ManagePackages => "Gerenciar pacotes NuGet...",
            Self::EditProjectFile => "Editar arquivo de projeto",
            Self::SetAsStartup => "Definir como projeto de inicialização",
            Self::ConfigureStartup => "Configurar projetos de inicialização...",
            Self::RemoveFromSolution => "Remover da solução",
            Self::Properties => "Propriedades",
            Self::ScopeToThis => "Escopo para este",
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
            Self::OpenInFileManager => AppIcon::FolderOpen,
            Self::OpenInTerminal => AppIcon::Console,
            Self::Build => AppIcon::Wrench,
            Self::Rebuild => AppIcon::Refresh,
            Self::Clean => AppIcon::Broom,
            Self::RestorePackages => AppIcon::ArrowDown,
            Self::ManagePackages => AppIcon::Cube,
            Self::SetAsStartup => AppIcon::Play,
            Self::ConfigureStartup => AppIcon::PlayCircle,
            Self::RemoveFromSolution => AppIcon::Dismiss,
            Self::Properties => AppIcon::Settings,
            Self::ScopeToThis => AppIcon::Layer,
        }
    }

    fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// Which commands already work. Each feature turns its own on in phase 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ready(u32);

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
            Build | Rebuild | Clean | RestorePackages => !ctx.is_busy,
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
    let groups: Vec<Vec<MenuItem>> = match effective_kind(target.kind, ctx.solution_kind) {
        TargetKind::Solution => vec![
            commands(&[Build, Rebuild, Clean]),
            commands(&[RestorePackages, ManagePackages]),
            commands(&[ConfigureStartup]),
            vec![add(&[NewProject, ExistingProject, NewSolutionFolder])],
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
                commands(&[Build, Rebuild, Clean]),
                commands(&[ScopeToThis]),
                vec![add(&[NewItem, NewFolder])],
                commands(&[ManagePackages]),
                match in_solution && ctx.is_runnable {
                    true => commands(&[SetAsStartup, EditProjectFile]),
                    false => commands(&[EditProjectFile]),
                },
                match in_solution {
                    true => commands(&[Paste, RemoveFromSolution]),
                    false => commands(&[Paste]),
                },
                commands(&[CopyFullPath, OpenInFileManager, OpenInTerminal]),
                commands(&[Properties]),
            ]
        }
        TargetKind::MissingProject => {
            vec![commands(&[RemoveFromSolution]), commands(&[CopyFullPath])]
        }
        TargetKind::Folder => vec![
            vec![add(&[NewItem, NewFolder])],
            commands(&[ScopeToThis]),
            commands(&[Cut, Copy, Paste, Delete, Rename]),
            commands(&[CopyFullPath, OpenInFileManager, OpenInTerminal]),
        ],
        TargetKind::File => vec![
            commands(&[Open]),
            commands(&[Cut, Copy, Paste, Delete, Rename]),
            commands(&[CopyFullPath, OpenInFileManager]),
        ],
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
mod tests {
    use super::*;
    use ExplorerCommand::*;

    fn target(kind: TargetKind) -> Target {
        Target { kind, path: PathBuf::from("/loja/Loja.Cli/Program.cs"), project: None }
    }

    fn context(ready: Ready, solution_kind: SolutionKind) -> MenuContext {
        MenuContext {
            ready,
            has_clipboard: true,
            solution_kind,
            is_startup: false,
            is_busy: false,
            is_runnable: true,
        }
    }

    /// The menu as text: commands by name, `-` for separators and `Adicionar[...]` for submenus.
    fn outline(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                MenuItem::Command { command, .. } => format!("{command:?}"),
                MenuItem::Submenu { label, items, .. } => {
                    format!("{label}[{}]", outline(items).join(","))
                }
                MenuItem::Separator => "-".into(),
            })
            .collect()
    }

    fn menu(kind: TargetKind, ready: Ready, solution_kind: SolutionKind) -> Vec<String> {
        outline(&menu_for(&target(kind), &context(ready, solution_kind)))
    }

    #[test]
    fn solution_menu_follows_visual_studio_order() {
        assert_eq!(
            menu(TargetKind::Solution, Ready::all(), SolutionKind::Solution),
            [
                "Build",
                "Rebuild",
                "Clean",
                "-",
                "RestorePackages",
                "ManagePackages",
                "-",
                "ConfigureStartup",
                "-",
                "Adicionar[NewProject,ExistingProject,NewSolutionFolder]",
                "-",
                "Paste",
                "RenameSolution",
                "-",
                "CopyFullPath",
                "OpenInFileManager",
                "OpenInTerminal",
            ]
        );
    }

    #[test]
    fn solution_folder_menu_only_adds() {
        assert_eq!(
            menu(TargetKind::SolutionFolder, Ready::all(), SolutionKind::Solution),
            ["Adicionar[NewProject,ExistingProject,NewSolutionFolder]"]
        );
    }

    #[test]
    fn project_menu_follows_visual_studio_order() {
        assert_eq!(
            menu(TargetKind::Project, Ready::all(), SolutionKind::Solution),
            [
                "Build",
                "Rebuild",
                "Clean",
                "-",
                "ScopeToThis",
                "-",
                "Adicionar[NewItem,NewFolder]",
                "-",
                "ManagePackages",
                "-",
                "SetAsStartup",
                "EditProjectFile",
                "-",
                "Paste",
                "RemoveFromSolution",
                "-",
                "CopyFullPath",
                "OpenInFileManager",
                "OpenInTerminal",
                "-",
                "Properties",
            ]
        );
    }

    #[test]
    fn missing_project_only_removes_or_copies_the_path() {
        assert_eq!(
            menu(TargetKind::MissingProject, Ready::all(), SolutionKind::Solution),
            ["RemoveFromSolution", "-", "CopyFullPath"]
        );
        let ready = Ready::only_open().with(CopyFullPath);
        assert_eq!(
            menu(TargetKind::MissingProject, ready, SolutionKind::Solution),
            ["CopyFullPath"]
        );
    }

    #[test]
    fn folder_menu_follows_visual_studio_order() {
        assert_eq!(
            menu(TargetKind::Folder, Ready::all(), SolutionKind::Solution),
            [
                "Adicionar[NewItem,NewFolder]",
                "-",
                "ScopeToThis",
                "-",
                "Cut",
                "Copy",
                "Paste",
                "Delete",
                "Rename",
                "-",
                "CopyFullPath",
                "OpenInFileManager",
                "OpenInTerminal",
            ]
        );
    }

    #[test]
    fn file_menu_follows_visual_studio_order() {
        assert_eq!(
            menu(TargetKind::File, Ready::all(), SolutionKind::Solution),
            [
                "Open",
                "-",
                "Cut",
                "Copy",
                "Paste",
                "Delete",
                "Rename",
                "-",
                "CopyFullPath",
                "OpenInFileManager",
            ]
        );
    }

    #[test]
    fn only_open_is_ready_at_first() {
        assert_eq!(menu(TargetKind::File, Ready::only_open(), SolutionKind::Solution), ["Open"]);
        for kind in [
            TargetKind::Solution,
            TargetKind::SolutionFolder,
            TargetKind::Project,
            TargetKind::MissingProject,
            TargetKind::Folder,
        ] {
            assert!(menu(kind, Ready::only_open(), SolutionKind::Solution).is_empty(), "{kind:?}");
        }
    }

    #[test]
    fn folder_opened_as_solution_gets_the_folder_menu() {
        assert_eq!(
            menu(TargetKind::Solution, Ready::all(), SolutionKind::Folder),
            menu(TargetKind::Folder, Ready::all(), SolutionKind::Solution)
        );
    }

    #[test]
    fn standalone_project_has_no_solution_items() {
        let items = menu(TargetKind::Project, Ready::all(), SolutionKind::Project);
        assert!(!items.iter().any(|item| item == "SetAsStartup" || item == "RemoveFromSolution"));
        assert!(items.iter().any(|item| item == "EditProjectFile"));
    }

    #[test]
    fn paste_waits_for_the_clipboard_and_startup_is_not_set_twice() {
        let ctx = MenuContext {
            ready: Ready::all(),
            has_clipboard: false,
            solution_kind: SolutionKind::Solution,
            is_startup: true,
            is_busy: false,
            is_runnable: true,
        };
        let items = menu_for(&target(TargetKind::Project), &ctx);
        let enabled = |wanted: ExplorerCommand| {
            items.iter().find_map(|item| match item {
                MenuItem::Command { command, enabled, .. } if *command == wanted => Some(*enabled),
                _ => None,
            })
        };
        assert_eq!(enabled(Paste), Some(false));
        assert_eq!(enabled(SetAsStartup), Some(false));
        assert_eq!(enabled(Build), Some(true));
    }

    #[test]
    fn only_executables_can_be_the_startup_project() {
        let mut ctx = MenuContext {
            ready: Ready::all(),
            has_clipboard: false,
            solution_kind: SolutionKind::Solution,
            is_startup: false,
            is_busy: false,
            is_runnable: false,
        };
        let offers = |ctx: &MenuContext| {
            menu_for(&target(TargetKind::Project), ctx)
                .iter()
                .any(|item| matches!(item, MenuItem::Command { command: SetAsStartup, .. }))
        };
        assert!(!offers(&ctx));
        ctx.is_runnable = true;
        assert!(offers(&ctx));
    }

    #[test]
    fn build_commands_wait_while_something_builds_or_runs() {
        let ctx = MenuContext {
            ready: Ready::all(),
            has_clipboard: false,
            solution_kind: SolutionKind::Solution,
            is_startup: false,
            is_busy: true,
            is_runnable: true,
        };
        let items = menu_for(&target(TargetKind::Solution), &ctx);
        let enabled = |wanted: ExplorerCommand| {
            items.iter().find_map(|item| match item {
                MenuItem::Command { command, enabled, .. } if *command == wanted => Some(*enabled),
                _ => None,
            })
        };
        for command in [Build, Rebuild, Clean, RestorePackages] {
            assert_eq!(enabled(command), Some(false), "{command:?}");
        }
        assert_eq!(enabled(ManagePackages), Some(true));
        assert_eq!(enabled(CopyFullPath), Some(true));
    }

    #[test]
    fn prune_drops_unready_items_empty_submenus_and_extra_separators() {
        let command = |command: ExplorerCommand| MenuItem::Command {
            command,
            label: command.label(),
            icon: command.icon(),
            enabled: true,
        };
        let items = vec![
            MenuItem::Separator,
            command(Build),
            MenuItem::Separator,
            MenuItem::Separator,
            MenuItem::Submenu {
                label: "Adicionar",
                icon: AppIcon::Add,
                items: vec![command(NewItem)],
            },
            MenuItem::Separator,
            command(Open),
            MenuItem::Separator,
            command(Delete),
            MenuItem::Separator,
        ];
        assert_eq!(outline(&prune(items, Ready::only_open())), ["Open"]);
    }

    #[test]
    fn ready_marks_each_command_on_its_own() {
        let ready = Ready::only_open().with(Delete);
        assert!(ready.is(Open) && ready.is(Delete));
        assert!(!ready.is(Rename));
        assert!(ExplorerCommand::ALL.iter().all(|command| Ready::all().is(*command)));
    }
}
