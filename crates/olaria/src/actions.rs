//! Application actions and shortcuts.

use gpui_kit::{
    Action, App, KeyBinding, NoAction, actions,
    component::{input, menu},
};
use olaria_core::config::settings::AutoSave;

actions!([
    NewProject,
    OpenProject,
    OpenFolder,
    Save,
    SaveAll,
    CloseDocument,
    CloseSolution,
    Quit,
    ToggleExplorer,
    ToggleOutput,
    ShowProblems,
    FindInFiles,
    GoToFile,
    RenameSymbol,
    FindReferences,
    FormatDocument,
    Build,
    Rebuild,
    Clean,
    Debug,
    Run,
    Watch,
    SendRequest,
    Stop,
    Pause,
    StepOver,
    StepInto,
    StepOut,
    ToggleBreakpoint,
    EditCondition,
    RunTests,
    ShowTests,
    ShowGit,
    ShowHistory,
    NewTerminal,
    ManagePackages,
    ManageSolutionPackages,
    ConfigurationManager,
    UseSystemTheme,
    UseLightTheme,
    UseDarkTheme,
    IncreaseScale,
    DecreaseScale,
    ResetScale,
    ZoomEditorIn,
    ZoomEditorOut,
]);

// Visual aids of the code (OLARIA-038). The first three act on the tab with the focus.
actions!([
    GoToMatchingBrace,
    NextReference,
    PreviousReference,
    ToggleWordWrap,
    ToggleDefaultWordWrap,
    ToggleWhitespace,
    ToggleWrapGlyphs,
    ToggleTrailingWhitespace,
    ToggleBracketColors,
    ToggleBracketMatch,
    ToggleReferenceHighlight,
]);

/// The menu's way to show spaces: the kit's menu would show only the first key of Ctrl+R, Ctrl+W.
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct SetShowWhitespace(pub bool);

/// Adds a column guide, or removes it if it is there.
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct ToggleColumnGuide(pub usize);

// Shortcuts of the "Soluções" tree. They only act with the focus on it, so they do not take
// Ctrl+C from the editor.
actions!([
    ExplorerOpen,
    ExplorerNewItem,
    ExplorerRename,
    ExplorerDelete,
    ExplorerCopy,
    ExplorerCut,
    ExplorerPaste,
    ExplorerCancelCut,
    ExplorerProperties,
]);

// Search, filters and views of the "Soluções" tree. They work from anywhere, as in Visual Studio.
actions!([
    ExplorerSearch,
    ExplorerSyncActive,
    ExplorerFilterPending,
    ExplorerFilterOpen,
    ExplorerCollapseAll,
    ToggleTrackActive,
]);

/// Interface size, as a percentage.
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct SetAppScale(pub u16);

/// Code size, as a percentage.
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct SetEditorZoom(pub u16);

#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct SetAutoSave(pub AutoSave);

/// Whether programs run in the Linux terminal rather than Olaria's.
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct RunOutside(pub bool);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-n", NewProject, None),
        KeyBinding::new("ctrl-shift-o", OpenProject, None),
        KeyBinding::new("ctrl-s", Save, None),
        KeyBinding::new("ctrl-shift-s", SaveAll, None),
        KeyBinding::new("ctrl-f4", CloseDocument, None),
        KeyBinding::new("ctrl-w", CloseDocument, None),
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("ctrl-alt-l", ToggleExplorer, None),
        KeyBinding::new("ctrl-alt-o", ToggleOutput, None),
        KeyBinding::new("ctrl-alt-e", ShowProblems, None),
        KeyBinding::new("ctrl-shift-f", FindInFiles, None),
        KeyBinding::new("ctrl-p", GoToFile, None),
        KeyBinding::new("ctrl-t", GoToFile, None),
        KeyBinding::new("ctrl-shift-b", Build, None),
        KeyBinding::new("f5", Debug, None),
        KeyBinding::new("ctrl-f5", Run, None),
        KeyBinding::new("alt-f10", Watch, None),
        KeyBinding::new("ctrl-alt-r", SendRequest, None),
        KeyBinding::new("shift-f5", Stop, None),
        KeyBinding::new("f9", ToggleBreakpoint, None),
        KeyBinding::new("shift-f9", EditCondition, None),
        KeyBinding::new("ctrl-shift-t", RunTests, None),
        KeyBinding::new("ctrl-shift-g", ShowGit, None),
        KeyBinding::new("f10", StepOver, None),
        KeyBinding::new("f11", StepInto, None),
        KeyBinding::new("shift-f11", StepOut, None),
        KeyBinding::new("ctrl-`", NewTerminal, None),
        // On many keyboards `+` shares the key with `=`, with or without Shift.
        KeyBinding::new("ctrl-=", IncreaseScale, None),
        KeyBinding::new("ctrl-+", IncreaseScale, None),
        KeyBinding::new("ctrl-shift-=", IncreaseScale, None),
        KeyBinding::new("ctrl--", DecreaseScale, None),
        KeyBinding::new("ctrl-0", ResetScale, None),
        // Only in the code: in the tree, F2 renames the file.
        KeyBinding::new("f2", RenameSymbol, Some("Input")),
        KeyBinding::new("shift-f12", FindReferences, None),
        KeyBinding::new("shift-alt-f", FormatDocument, None),
        KeyBinding::new("f12", input::GoToDefinition, Some("Input")),
        KeyBinding::new("ctrl-space", input::ShowCompletions, Some("Input")),
        KeyBinding::new("alt-enter", input::ToggleCodeActions, Some("Input")),
    ]);
    // Like Visual Studio. Ctrl+] and Ctrl+[ indented in the kit; Tab and Shift+Tab still do.
    cx.bind_keys([
        KeyBinding::new("ctrl-e ctrl-w", ToggleWordWrap, Some("Input")),
        KeyBinding::new("alt-z", ToggleWordWrap, Some("Input")),
        KeyBinding::new("ctrl-r ctrl-w", ToggleWhitespace, Some("Input")),
        KeyBinding::new("ctrl-]", GoToMatchingBrace, Some("Input")),
        KeyBinding::new("ctrl-[", NoAction, Some("Input")),
        KeyBinding::new("ctrl-shift-down", NextReference, Some("Input")),
        KeyBinding::new("ctrl-shift-up", PreviousReference, Some("Input")),
    ]);
    cx.bind_keys([
        KeyBinding::new("enter", ExplorerOpen, Some("Explorer")),
        KeyBinding::new("ctrl-shift-a", ExplorerNewItem, Some("Explorer")),
        KeyBinding::new("f2", ExplorerRename, Some("Explorer")),
        KeyBinding::new("delete", ExplorerDelete, Some("Explorer")),
        KeyBinding::new("ctrl-c", ExplorerCopy, Some("Explorer")),
        KeyBinding::new("ctrl-x", ExplorerCut, Some("Explorer")),
        KeyBinding::new("ctrl-v", ExplorerPaste, Some("Explorer")),
        KeyBinding::new("escape", ExplorerCancelCut, Some("Explorer")),
        KeyBinding::new("alt-enter", ExplorerProperties, Some("Explorer")),
        // The Menu key, next to the right Ctrl, does what Shift+F10 does.
        KeyBinding::new("menu", menu::ShowContextMenu, Some("Explorer")),
        KeyBinding::new("ctrl-;", ExplorerSearch, None),
        KeyBinding::new("ctrl-[ s", ExplorerSyncActive, None),
        KeyBinding::new("ctrl-[ p", ExplorerFilterPending, None),
        KeyBinding::new("ctrl-[ o", ExplorerFilterOpen, None),
        KeyBinding::new("ctrl-shift--", ExplorerCollapseAll, Some("Explorer")),
    ]);
    // In the terminal, these combinations belong to the running program.
    let keys = ["ctrl-s", "ctrl-w", "ctrl-p", "ctrl-t", "ctrl-q"];
    cx.bind_keys(keys.map(|key| KeyBinding::new(key, NoAction, Some("Terminal"))));
}
