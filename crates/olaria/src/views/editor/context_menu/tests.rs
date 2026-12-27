use super::*;
use ExplorerCommand::*;

fn target(kind: TargetKind) -> Target {
    Target { kind, path: PathBuf::from("/loja/Loja.Cli/Program.cs"), project: None, name: None }
}

fn context(ready: Ready, solution_kind: SolutionKind) -> MenuContext {
    MenuContext {
        ready,
        has_clipboard: true,
        solution_kind,
        is_startup: false,
        is_busy: false,
        is_runnable: true,
        filter: None,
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
            "Analisar e Limpar Código[CleanUp]",
            "-",
            "RestorePackages",
            "ManageSolutionPackages",
            "ConvertToCentral",
            "-",
            "ConfigureStartup",
            "-",
            "SaveAsFilter",
            "-",
            "Adicionar[NewProject,ExistingProject,NewSolutionFolder,NewEditorConfig]",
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
            "Publish",
            "-",
            "Analisar e Limpar Código[CleanUp]",
            "-",
            "ScopeToThis",
            "-",
            "Adicionar[NewItem,NewFolder,NewEditorConfig,AddDockerSupport,AddOrchestratorSupport]",
            "-",
            "ManagePackages",
            "ManageUserSecrets",
            "-",
            "SetAsStartup",
            "EditProjectFile",
            "-",
            "Paste",
            "RemoveFromSolution",
            "-",
            "UnloadProject",
            "UnloadOthers",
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
    assert_eq!(menu(TargetKind::MissingProject, ready, SolutionKind::Solution), ["CopyFullPath"]);
}

#[test]
fn folder_menu_follows_visual_studio_order() {
    assert_eq!(
        menu(TargetKind::Folder, Ready::all(), SolutionKind::Solution),
        [
            "Adicionar[NewItem,NewFolder,NewEditorConfig]",
            "-",
            "ScopeToThis",
            "-",
            "Cut",
            "Copy",
            "Paste",
            "Delete",
            "Rename",
            "-",
            "ViewHistory",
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
            "ViewHistory",
            "-",
            "CopyFullPath",
            "CompareWith",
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
        filter: None,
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
        filter: None,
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
        filter: None,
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
    assert_eq!(enabled(ManageSolutionPackages), Some(true));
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
        MenuItem::Submenu { label: "Adicionar", icon: AppIcon::Add, items: vec![command(NewItem)] },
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

#[test]
fn dependencies_menu_follows_visual_studio_order() {
    assert_eq!(
        menu(TargetKind::Dependencies, Ready::all(), SolutionKind::Solution),
        ["AddProjectReference", "AddAssemblyReference", "ManagePackages", "-", "RestorePackages"]
    );
    assert_eq!(
        menu(TargetKind::Packages, Ready::all(), SolutionKind::Solution),
        ["ManagePackages", "UpdateAllPackages"]
    );
    assert_eq!(
        menu(TargetKind::Projects, Ready::all(), SolutionKind::Solution),
        ["AddProjectReference"]
    );
}

#[test]
fn package_and_reference_menus() {
    let solution = SolutionKind::Solution;
    assert_eq!(
        menu(TargetKind::Package, Ready::all(), solution),
        ["UpdatePackage", "RemoveReference", "-", "OpenOnNuget"]
    );
    assert_eq!(
        menu(TargetKind::TransitivePackage, Ready::all(), solution),
        ["InstallAsDirect", "OpenOnNuget"]
    );
    assert_eq!(
        menu(TargetKind::ProjectReference, Ready::all(), solution),
        ["GoToProject", "RemoveReference"]
    );
    assert_eq!(
        menu(TargetKind::Assembly, Ready::all(), solution),
        ["RemoveReference", "CopyFullPath"]
    );
    assert_eq!(menu(TargetKind::Analyzer, Ready::all(), solution), ["CopyFullPath"]);
    assert!(menu(TargetKind::DependencyGroup, Ready::all(), solution).is_empty());
}

#[test]
fn dependency_nodes_never_offer_file_commands() {
    let file_commands = ["Rename", "Copy", "Cut", "Paste", "Delete"];
    for kind in [
        TargetKind::Dependencies,
        TargetKind::Packages,
        TargetKind::Projects,
        TargetKind::DependencyGroup,
        TargetKind::Package,
        TargetKind::TransitivePackage,
        TargetKind::ProjectReference,
        TargetKind::Assembly,
        TargetKind::Framework,
        TargetKind::Analyzer,
    ] {
        assert!(kind.is_dependency());
        let items = menu(kind, Ready::all(), SolutionKind::Solution);
        assert!(!items.iter().any(|item| file_commands.contains(&item.as_str())), "{kind:?}");
    }
}

#[test]
fn a_framework_without_a_folder_has_no_menu() {
    let ctx = context(Ready::all(), SolutionKind::Solution);
    let target = Target {
        kind: TargetKind::Framework,
        path: PathBuf::new(),
        project: None,
        name: Some("Microsoft.NETCore.App".into()),
    };
    assert!(menu_for(&target, &ctx).is_empty());
}

#[test]
fn unloaded_project_reloads_and_filter_toggles_unloaded() {
    assert_eq!(
        menu(TargetKind::UnloadedProject, Ready::all(), SolutionKind::Solution),
        ["ReloadProject", "-", "EditProjectFile", "RemoveFromSolution", "-", "CopyFullPath"]
    );
    let mut ctx = context(Ready::all(), SolutionKind::Solution);
    ctx.filter = Some(false);
    let items = outline(&menu_for(&target(TargetKind::Solution), &ctx));
    assert!(items.contains(&"ShowUnloaded".to_owned()), "{items:?}");
    ctx.filter = Some(true);
    let items = outline(&menu_for(&target(TargetKind::Solution), &ctx));
    assert!(items.contains(&"HideUnloaded".to_owned()), "{items:?}");
}
