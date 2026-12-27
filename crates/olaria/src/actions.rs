//! Application actions and shortcuts.

use gpui_kit::{
    Action, App, KeyBinding, NoAction, actions, base,
    component::{input, menu},
};
use olaria_core::{
    config::settings::{AutoSave, MapWidth, ScrollbarMode},
    language::refactoring::Refactoring,
};

use crate::views::editor::DebugPanelKind;

actions!([
    NewProject,
    OpenProject,
    OpenFolder,
    CloneRepository,
    Save,
    SaveAll,
    CloseDocument,
    CloseSolution,
    Quit,
    ToggleExplorer,
    ToggleOutput,
    ShowProblems,
    ShowClassView,
    ShowObjectBrowser,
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
    ShowGitRepository,
    ShowGitSettings,
    ShowPullRequests,
    ShowAccounts,
    GitFetch,
    GitPull,
    GitPush,
    GitSync,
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
    FindNext,
    FindPrevious,
    GoToAll,
    GoToLine,
    NavigateBackward,
    NavigateForward,
    ReplaceInFiles,
    UndoReplaceInFiles,
]);

// "Janela" menu, as in Visual Studio.
actions!([
    NewWindow,
    SplitDocument,
    NewVerticalGroup,
    NewHorizontalGroup,
    MoveToNextGroup,
    MoveToPreviousGroup,
    CloseAllDocuments,
    TogglePinTab,
    PromotePreview,
    NextTab,
    PreviousTab,
    PreviousUsedTab,
]);

// "Espiar Definição" and the hierarchies (OLARIA-042).
actions!([
    PeekDefinition,
    ClosePeek,
    GoToImplementation,
    GoToBase,
    GoToTypeDefinition,
    ShowCallHierarchy,
    ShowTypeHierarchy,
]);

/// Editar › Refatorar (OLARIA-043), on the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Action)]
#[action(namespace = olaria, no_json)]
pub struct Refactor(pub Refactoring);

/// One of the "Abas e Janelas" options, from the "Janela" menu until the Options screen exists.
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct SetTabOption(pub TabOption);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabOption {
    Placement(olaria_core::config::settings::TabPlacement),
    MultiRow,
    PinnedRow,
    ColorByProject,
    CloseOnHover,
    InsertLeft,
    Preview,
}

// Shortcuts of the quick find bar, active with the focus in it.
actions!([
    ToggleMatchCase,
    ToggleWholeWord,
    ToggleRegex,
    TogglePreserveCase,
    QuickReplaceNext,
    QuickReplaceAll,
    CloseQuickFind,
]);

// Visual aids of the code (OLARIA-038). The first three act on the tab with the focus.
actions!([
    GoToMatchingBrace,
    NextReference,
    PreviousReference,
    ToggleWordWrap,
    NextChange,
    PreviousChange,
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

// The scrollbar of the code (OLARIA-035).
actions!([
    ToggleMapPreview,
    ToggleScrollbarChanges,
    ToggleScrollbarMarks,
    ToggleScrollbarBreakpoints,
    ToggleScrollbarCursor,
]);

/// "Usar modo de barra" or "Usar modo de mapa".
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct SetScrollbarMode(pub ScrollbarMode);

#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct SetMapWidth(pub MapWidth);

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

// Edit › Advanced, in the code editor only (not in one-line fields).
actions!([
    DuplicateSelection,
    MoveLinesUp,
    MoveLinesDown,
    DeleteLines,
    CutLines,
    CutSelectionOrLine,
    PasteSelectionOrLines,
    OpenLineAbove,
    OpenLineBelow,
    MakeUppercase,
    MakeLowercase,
    JoinLines,
    CommentSelection,
    UncommentSelection,
    ToggleLineComment,
    ToggleBlockComment,
    InsertNextMatchingCaret,
    InsertCaretsAtAllMatching,
    RemoveLastSecondaryCaret,
    SkipMatchingCaret,
    ExpandSnippet,
    NextSnippetField,
    PreviousSnippetField,
    FinishSnippet,
    LeaveSnippet,
    InsertSnippet,
    SurroundWith,
    OpenSnippetManager,
    PasteFromClipboardRing,
]);

// Edit › Outlining (OLARIA-031), all chords of Ctrl+M, in the code editor.
actions!([
    ToggleOutliningExpansion,
    ToggleAllOutlining,
    CollapseToDefinitions,
    CollapseCurrentRegion,
    ExpandCurrentRegion,
    HideSelection,
    StopHidingCurrent,
    StopOutlining,
    ToggleStickyScroll,
    ToggleCollapseRegionsOnOpen,
    ToggleCollapseUsingsOnOpen,
]);

// Bookmarks and the Task List (OLARIA-037), from anywhere, as in Visual Studio.
actions!([
    ToggleBookmark,
    NextBookmark,
    PreviousBookmark,
    NextBookmarkInFolder,
    PreviousBookmarkInFolder,
    ClearBookmarks,
    ShowBookmarks,
    ShowTaskList,
]);

// Comparing files (OLARIA-040): the editor's menu, on the active document.
actions!([CompareWithSaved]);

// Git, in the document in use.
actions!([NextConflict, PreviousConflict]);
actions!([ToggleBlame, ShowFileHistory, ShowSelectionHistory, CompareWithUnmodified]);

// Editar › IntelliSense: "Informações de Parâmetro" and its popup, and the inlay hints that show
// while the keys are held.
actions!([ShowParameterInfo, CloseParameterInfo, NextOverload, PreviousOverload, HoldInlayHints,]);

/// An option of C# to turn on or off (Options › Editor de Texto › C#).
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct SetLanguageOption(pub LanguageOption);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageOption {
    SemanticColors,
    PreviewRefactorings,
    DecompiledSources,
    PackageSources,
    Hints(olaria_core::language::options::HintDisplay),
    Hint(olaria_core::language::options::HintKind),
    Lens(olaria_core::language::lens::LensKind),
    Analysis(olaria_core::language::options::AnalysisScope),
}

// CodeLens (OLARIA-047): the references of the member at the cursor.
actions!([ShowLensReferences]);

// Limpeza de Código (OLARIA-044).
actions!([RunCleanup, CleanupOnSave, ConfigureCleanup]);

/// Which profile the broom runs: 0 or 1.
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct UseCleanupProfile(pub usize);

// The Markdown editor (OLARIA-039): preview and formatting.
actions!([ShowMarkdownPreview, MarkdownBold, MarkdownItalic]);

/// An Edit › Advanced item whose shortcut is a chord, chosen in the menu. The menu shows only
/// the first key of a binding, so these items show the whole chord themselves and carry this
/// unbound action instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Action)]
#[action(namespace = olaria, no_json)]
pub struct MenuChord(pub Chord);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chord {
    Comment,
    Uncomment,
    ToggleLineComment,
    SkipMatch,
    JoinLines,
    ToggleOutliningExpansion,
    ToggleAllOutlining,
    CollapseToDefinitions,
    CollapseCurrent,
    ExpandCurrent,
    HideSelection,
    StopHidingCurrent,
    StopOutlining,
    InsertSnippet,
    SurroundWith,
    SnippetManager,
    ToggleBookmark,
    NextBookmark,
    PreviousBookmark,
    NextBookmarkInFolder,
    PreviousBookmarkInFolder,
    ClearBookmarks,
    ShowBookmarks,
    ShowTaskList,
    GitRepository,
    Blame,
    QuickInfo,
    CallHierarchy,
    Cleanup,
    BreakpointCondition,
    FunctionBreakpoint,
    DebugWindow(DebugPanelKind),
    ParallelStacks,
    Refactor(Refactoring),
    TestExplorer,
    RunAllTests,
    RunLastTests,
    RunFailedTests,
}

impl Chord {
    pub fn action(self) -> Box<dyn Action> {
        match self {
            Self::Comment => Box::new(CommentSelection),
            Self::Cleanup => Box::new(RunCleanup),
            Self::Uncomment => Box::new(UncommentSelection),
            Self::ToggleLineComment => Box::new(ToggleLineComment),
            Self::SkipMatch => Box::new(SkipMatchingCaret),
            Self::JoinLines => Box::new(JoinLines),
            Self::ToggleOutliningExpansion => Box::new(ToggleOutliningExpansion),
            Self::ToggleAllOutlining => Box::new(ToggleAllOutlining),
            Self::CollapseToDefinitions => Box::new(CollapseToDefinitions),
            Self::CollapseCurrent => Box::new(CollapseCurrentRegion),
            Self::ExpandCurrent => Box::new(ExpandCurrentRegion),
            Self::HideSelection => Box::new(HideSelection),
            Self::StopHidingCurrent => Box::new(StopHidingCurrent),
            Self::StopOutlining => Box::new(StopOutlining),
            Self::InsertSnippet => Box::new(InsertSnippet),
            Self::SurroundWith => Box::new(SurroundWith),
            Self::SnippetManager => Box::new(OpenSnippetManager),
            Self::ToggleBookmark => Box::new(ToggleBookmark),
            Self::NextBookmark => Box::new(NextBookmark),
            Self::PreviousBookmark => Box::new(PreviousBookmark),
            Self::NextBookmarkInFolder => Box::new(NextBookmarkInFolder),
            Self::PreviousBookmarkInFolder => Box::new(PreviousBookmarkInFolder),
            Self::ClearBookmarks => Box::new(ClearBookmarks),
            Self::ShowBookmarks => Box::new(ShowBookmarks),
            Self::ShowTaskList => Box::new(ShowTaskList),
            Self::GitRepository => Box::new(ShowGitRepository),
            Self::Blame => Box::new(ToggleBlame),
            Self::CallHierarchy => Box::new(ShowCallHierarchy),
            Self::ParallelStacks => Box::new(ShowParallelStacks),
            Self::BreakpointCondition => Box::new(EditCondition),
            Self::FunctionBreakpoint => Box::new(NewFunctionBreakpoint),
            Self::DebugWindow(kind) => Box::new(ShowDebugWindow(kind)),
            Self::Refactor(refactoring) => Box::new(Refactor(refactoring)),
            Self::QuickInfo => Box::new(input::ShowHover),
            Self::TestExplorer => Box::new(ShowTests),
            Self::RunAllTests => Box::new(RunTests),
            Self::RunLastTests => Box::new(RunLastTests),
            Self::RunFailedTests => Box::new(RunFailedTests),
        }
    }
}

/// Where the Edit › Advanced shortcuts act: the code editor, not one-line fields.
pub const CODE_EDITOR: &str = "Input && mode == editor";

/// Shows a window of the debugger ("Depurar › Janelas").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Action)]
#[action(namespace = olaria, no_json)]
pub struct ShowDebugWindow(pub DebugPanelKind);

// "Inspeção Rápida": watches the expression at the cursor (OLARIA-049).
actions!([QuickWatch]);

// Where the program goes (OLARIA-051).
actions!([
    RunToCursor,
    ForceRunToCursor,
    ToggleJustMyCode,
    ToggleStepOverProperties,
    ToggleExternalCode,
]);

// Compilar menu: only the current project, cancel and the output of MSBuild (OLARIA-064).
actions!([BuildProject, RebuildProject, CleanProject, CancelBuild, ToggleBinaryLog]);

// Gerenciador de Testes: run the ones that failed and repeat the last run (OLARIA-067).
actions!([RunFailedTests, RunLastTests]);

// Cobertura de código, testes após compilar e listas de reprodução (OLARIA-068).
actions!([AnalyzeCoverage, ToggleRunTestsAfterBuild]);

/// "Configurar Configurações de Execução": the `.runsettings` used, or none.
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct UseRunSettings(pub Option<std::path::PathBuf>);

/// Shows a `.playlist` in the Test Explorer.
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct OpenPlaylist(pub std::path::PathBuf);

// "Gerenciador de Pontos de Extremidade" (OLARIA-069).
actions!([ShowEndpoints]);

// "Contêineres" (OLARIA-070).
actions!([ShowContainers]);

// "Publicar <Projeto>" (OLARIA-065).
actions!([PublishProject]);

// "Propriedades de Depuração de <Projeto>": the launch profiles screen (OLARIA-066).
actions!([ShowLaunchProfiles]);

/// "Verbosidade da saída do build".
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct SetBuildVerbosity(pub olaria_core::dotnet::commands::Verbosity);

// Memory, processor and profiles (OLARIA-055).
actions!([ShowDiagnostics, ShowProfiler]);

// "Recarga Dinâmica" (OLARIA-054). `Watch` applies the changes, or starts the program with it.
actions!([ToggleApplyOnSave, ToggleHotReload, RestartHotReload]);

/// "Executar até o Cursor" at a line, 0-based, of the active tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Action)]
#[action(namespace = olaria, no_json)]
pub struct RunToLine(pub usize);

/// "Entrar em Específico": which one of the calls of the current line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Action)]
#[action(namespace = olaria, no_json)]
pub struct StepIntoCall(pub usize);

// The breakpoint of the cursor's line, and the ones of functions (OLARIA-050).
// "Pilhas Paralelas".
actions!([ShowParallelStacks]);
actions!([ToggleBreakpointEnabled, NewFunctionBreakpoint, DeleteAllBreakpoints]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakpointCommand {
    Toggle,
    Enable,
    Settings,
    Labels,
}

/// The menu of the margin: the line, 0-based, and what to do with its breakpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Action)]
#[action(namespace = olaria, no_json)]
pub struct ChangeBreakpoint {
    pub line: usize,
    pub command: BreakpointCommand,
}

// Running programs and several at once (OLARIA-052). `StopProcess` ends only the one in the bar.
actions!([AttachToProcess, ReattachToProcess, DetachAll, StopProcess]);

/// The bar with the program and the call being looked at.
pub const DEBUG_LOCATION: &str = "DebugLocation";

/// The code editor of a tab with a snippet being filled.
/// The code editor while "Informações de Parâmetro" is open, and with overloads to choose from.
pub const SIGNATURE: &str = "SignatureHelp > Input && mode == editor";
/// The code inside "Espiar Definição".
pub const PEEK: &str = "Peek > Input && mode == editor";
pub const OVERLOADS: &str = "Overloads > Input && mode == editor";

pub const SNIPPET: &str = "Snippet > Input && mode == editor";

/// Interface size, as a percentage.
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct SetAppScale(pub u16);

/// "Ir para Tudo" with a filter chosen, as `Ctrl+1, T` (types).
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct GoToFiltered(pub olaria_core::navigation::Filter);

/// Goes back (negative) or forward this many places at once, from the list of the toolbar.
#[derive(Debug, Clone, PartialEq, Action)]
#[action(namespace = olaria, no_json)]
pub struct NavigateSteps(pub i32);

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
        KeyBinding::new("ctrl-\\ ctrl-e", ShowProblems, None),
        KeyBinding::new("ctrl-\\ e", ShowProblems, None),
        KeyBinding::new("ctrl-shift-c", ShowClassView, None),
        KeyBinding::new("ctrl-alt-j", ShowObjectBrowser, None),
        KeyBinding::new("ctrl-shift-f", FindInFiles, None),
        KeyBinding::new("ctrl-shift-h", ReplaceInFiles, None),
        KeyBinding::new("f3", FindNext, None),
        KeyBinding::new("shift-f3", FindPrevious, None),
        KeyBinding::new("alt-c", ToggleMatchCase, Some("QuickFind")),
        KeyBinding::new("alt-w", ToggleWholeWord, Some("QuickFind")),
        KeyBinding::new("alt-e", ToggleRegex, Some("QuickFind")),
        KeyBinding::new("alt-v", TogglePreserveCase, Some("QuickFind")),
        KeyBinding::new("alt-r", QuickReplaceNext, Some("QuickFind")),
        KeyBinding::new("alt-a", QuickReplaceAll, Some("QuickFind")),
        // Deeper than the field's own Escape, so it closes the bar instead.
        KeyBinding::new("escape", CloseQuickFind, Some("QuickFind > Input")),
        KeyBinding::new("ctrl-p", GoToFile, None),
        KeyBinding::new("ctrl-t", GoToAll, None),
        KeyBinding::new("ctrl-g", GoToLine, None),
        KeyBinding::new("alt-left", NavigateBackward, None),
        KeyBinding::new("alt-right", NavigateForward, None),
        KeyBinding::new("ctrl-shift-b", Build, None),
        KeyBinding::new("ctrl-pause", CancelBuild, None),
        KeyBinding::new("f5", Debug, None),
        KeyBinding::new("ctrl-f5", Run, None),
        KeyBinding::new("alt-f10", Watch, None),
        KeyBinding::new("ctrl-alt-f2", ShowDiagnostics, None),
        KeyBinding::new("alt-f2", ShowProfiler, None),
        KeyBinding::new("ctrl-alt-r", SendRequest, None),
        KeyBinding::new("shift-f5", Stop, None),
        KeyBinding::new("shift-f5", StopProcess, Some(DEBUG_LOCATION)),
        KeyBinding::new("ctrl-alt-pause", Pause, None),
        KeyBinding::new("ctrl-alt-p", AttachToProcess, None),
        KeyBinding::new("shift-alt-p", ReattachToProcess, None),
        KeyBinding::new("f9", ToggleBreakpoint, None),
        KeyBinding::new("alt-f9 c", EditCondition, None),
        KeyBinding::new("ctrl-f10", RunToCursor, None),
        KeyBinding::new("ctrl-shift-alt-f10", ForceRunToCursor, None),
        KeyBinding::new("ctrl-f9", ToggleBreakpointEnabled, None),
        KeyBinding::new("ctrl-shift-f9", DeleteAllBreakpoints, None),
        KeyBinding::new("ctrl-k b", NewFunctionBreakpoint, None),
        KeyBinding::new("shift-f9", QuickWatch, None),
        KeyBinding::new("ctrl-alt-i", ShowDebugWindow(DebugPanelKind::Immediate), None),
        KeyBinding::new("ctrl-alt-v a", ShowDebugWindow(DebugPanelKind::Autos), None),
        KeyBinding::new("ctrl-alt-v l", ShowDebugWindow(DebugPanelKind::Locals), None),
        KeyBinding::new("ctrl-alt-w 1", ShowDebugWindow(DebugPanelKind::Watch), None),
        KeyBinding::new("ctrl-alt-c", ShowDebugWindow(DebugPanelKind::CallStack), None),
        KeyBinding::new("ctrl-alt-b", ShowDebugWindow(DebugPanelKind::Breakpoints), None),
        KeyBinding::new("ctrl-alt-h", ShowDebugWindow(DebugPanelKind::Threads), None),
        KeyBinding::new("ctrl-alt-u", ShowDebugWindow(DebugPanelKind::Modules), None),
        KeyBinding::new("ctrl-shift-d s", ShowParallelStacks, None),
        KeyBinding::new("ctrl-shift-t", RunTests, None),
        // Visual Studio's chords for the tests.
        KeyBinding::new("ctrl-r a", RunTests, None),
        KeyBinding::new("ctrl-r l", RunLastTests, None),
        KeyBinding::new("ctrl-r f", RunFailedTests, None),
        KeyBinding::new("ctrl-e t", ShowTests, None),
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
        // Alone, after the time a chord takes; followed by another key, Visual Studio's Git windows.
        KeyBinding::new("ctrl-0", ResetScale, None),
        KeyBinding::new("ctrl-0 ctrl-r", ShowGitRepository, None),
        KeyBinding::new("ctrl-0 r", ShowGitRepository, None),
        KeyBinding::new("ctrl-0 ctrl-g", ShowGit, None),
        KeyBinding::new("ctrl-0 g", ShowGit, None),
        KeyBinding::new("ctrl-0 ctrl-a", ToggleBlame, None),
        KeyBinding::new("ctrl-0 a", ToggleBlame, None),
        KeyBinding::new("ctrl-alt-pagedown", NextTab, None),
        KeyBinding::new("ctrl-alt-pageup", PreviousTab, None),
        KeyBinding::new("ctrl-alt-home", PromotePreview, None),
        KeyBinding::new("ctrl-tab", PreviousUsedTab, None),
        // Only in the code: in the tree, F2 renames the file.
        // The menus show the last one.
        KeyBinding::new("ctrl-r ctrl-r", RenameSymbol, Some(CODE_EDITOR)),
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
        KeyBinding::new("alt-f5", NextChange, None),
        KeyBinding::new("shift-alt-f5", PreviousChange, None),
        KeyBinding::new("ctrl-r ctrl-w", ToggleWhitespace, Some("Input")),
        KeyBinding::new("ctrl-]", GoToMatchingBrace, Some("Input")),
        KeyBinding::new("ctrl-[", NoAction, Some("Input")),
        KeyBinding::new("ctrl-shift-down", NextReference, Some("Input")),
        KeyBinding::new("ctrl-shift-up", PreviousReference, Some("Input")),
    ]);
    // Ctrl+1 and a letter choose the filter of "Ir para Tudo", with or without Ctrl on the letter.
    {
        use olaria_core::navigation::Filter;
        let filters = [
            ("ctrl-1 ctrl-f", "ctrl-1 f", Filter::Files),
            ("ctrl-1 ctrl-r", "ctrl-1 r", Filter::Recent),
            ("ctrl-1 ctrl-t", "ctrl-1 t", Filter::Types),
            ("ctrl-1 ctrl-m", "ctrl-1 m", Filter::Members),
            ("ctrl-1 ctrl-s", "ctrl-1 s", Filter::Symbols),
        ];
        cx.bind_keys(filters.into_iter().flat_map(|(with_ctrl, plain, filter)| {
            [
                KeyBinding::new(with_ctrl, GoToFiltered(filter), None),
                KeyBinding::new(plain, GoToFiltered(filter), None),
            ]
        }));
    }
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
    let code = Some(CODE_EDITOR);
    cx.bind_keys([
        KeyBinding::new("ctrl-d", DuplicateSelection, code),
        KeyBinding::new("alt-up", PreviousConflict, Some("MergeEditor")),
        KeyBinding::new("alt-down", NextConflict, Some("MergeEditor")),
        KeyBinding::new("alt-up", MoveLinesUp, code),
        KeyBinding::new("alt-down", MoveLinesDown, code),
        KeyBinding::new("ctrl-shift-l", DeleteLines, code),
        KeyBinding::new("ctrl-l", CutLines, code),
        KeyBinding::new("ctrl-x", CutSelectionOrLine, code),
        KeyBinding::new("ctrl-v", PasteSelectionOrLines, code),
        KeyBinding::new("ctrl-enter", OpenLineAbove, code),
        KeyBinding::new("ctrl-shift-enter", OpenLineBelow, code),
        KeyBinding::new("ctrl-shift-u", MakeUppercase, code),
        KeyBinding::new("ctrl-u", MakeLowercase, code),
        KeyBinding::new("shift-alt-l shift-alt-j", JoinLines, code),
        KeyBinding::new("ctrl-k ctrl-c", CommentSelection, code),
        KeyBinding::new("ctrl-k ctrl-u", UncommentSelection, code),
        KeyBinding::new("ctrl-k ctrl-/", ToggleLineComment, code),
        // Some keyboards report the shifted character (`?`, `>`, `:`, `<`) instead of Shift plus
        // the key; the menus show the last binding of each action.
        KeyBinding::new("ctrl-?", ToggleBlockComment, code),
        KeyBinding::new("ctrl-shift-/", ToggleBlockComment, code),
        KeyBinding::new("alt->", InsertNextMatchingCaret, code),
        KeyBinding::new("shift-alt-.", InsertNextMatchingCaret, code),
        KeyBinding::new("alt-:", InsertCaretsAtAllMatching, code),
        KeyBinding::new("shift-alt-;", InsertCaretsAtAllMatching, code),
        KeyBinding::new("alt-<", RemoveLastSecondaryCaret, code),
        KeyBinding::new("shift-alt-,", RemoveLastSecondaryCaret, code),
        KeyBinding::new("ctrl-k ctrl-e", RunCleanup, code),
        KeyBinding::new("alt-2", ShowLensReferences, code),
        KeyBinding::new("ctrl-k ctrl-d", SkipMatchingCaret, code),
        KeyBinding::new("ctrl-m ctrl-m", ToggleOutliningExpansion, code),
        KeyBinding::new("ctrl-m ctrl-l", ToggleAllOutlining, code),
        KeyBinding::new("ctrl-m ctrl-o", CollapseToDefinitions, code),
        KeyBinding::new("ctrl-m ctrl-s", CollapseCurrentRegion, code),
        KeyBinding::new("ctrl-m ctrl-e", ExpandCurrentRegion, code),
        KeyBinding::new("ctrl-m ctrl-h", HideSelection, code),
        KeyBinding::new("ctrl-m ctrl-u", StopHidingCurrent, code),
        KeyBinding::new("ctrl-m ctrl-p", StopOutlining, code),
        // A word that is a snippet's shortcut expands with Tab; anywhere else Tab indents.
        KeyBinding::new("tab", ExpandSnippet, code),
        KeyBinding::new("ctrl-k ctrl-x", InsertSnippet, code),
        KeyBinding::new("ctrl-k v", ShowMarkdownPreview, code),
        KeyBinding::new("ctrl-b", MarkdownBold, code),
        KeyBinding::new("ctrl-i", MarkdownItalic, code),
        KeyBinding::new("ctrl-k ctrl-s", SurroundWith, code),
        KeyBinding::new("ctrl-shift-v", PasteFromClipboardRing, code),
        KeyBinding::new("ctrl-k ctrl-i", input::ShowHover, code),
        KeyBinding::new("ctrl-shift-space", ShowParameterInfo, code),
        KeyBinding::new("alt-f1", HoldInlayHints, code),
        KeyBinding::new("alt-f12", PeekDefinition, code),
        KeyBinding::new("ctrl-f12", GoToImplementation, code),
        KeyBinding::new("alt-home", GoToBase, code),
        KeyBinding::new("ctrl-k ctrl-t", ShowCallHierarchy, code),
        KeyBinding::new("ctrl-r ctrl-m", Refactor(Refactoring::ExtractMethod), code),
        KeyBinding::new("ctrl-r ctrl-i", Refactor(Refactoring::ExtractInterface), code),
        KeyBinding::new("ctrl-r ctrl-e", Refactor(Refactoring::EncapsulateField), code),
        // As in Visual Studio, Shift+Alt+←/→ widen a block of cursors one column at a time (the
        // kit uses them to select words, which Ctrl+Shift+←/→ still do).
        KeyBinding::new("shift-alt-left", base::actions::SelectLeft, code),
        KeyBinding::new("shift-alt-right", base::actions::SelectRight, code),
    ]);
    // While a snippet is being filled, these keys go through its fields.
    let snippet = Some(SNIPPET);
    cx.bind_keys([
        KeyBinding::new("tab", NextSnippetField, snippet),
        KeyBinding::new("shift-tab", PreviousSnippetField, snippet),
        KeyBinding::new("enter", FinishSnippet, snippet),
        KeyBinding::new("escape", LeaveSnippet, snippet),
    ]);
    // Before the parameters, which close first.
    cx.bind_keys([KeyBinding::new("escape", ClosePeek, Some(PEEK))]);
    // "Informações de Parâmetro" is open.
    cx.bind_keys([
        KeyBinding::new("escape", CloseParameterInfo, Some(SIGNATURE)),
        KeyBinding::new("up", PreviousOverload, Some(OVERLOADS)),
        KeyBinding::new("down", NextOverload, Some(OVERLOADS)),
    ]);
    cx.bind_keys([KeyBinding::new("ctrl-k ctrl-b", OpenSnippetManager, None)]);
    // Bookmarks and the Task List, from anywhere (VS: Ctrl+K, Ctrl+K and friends; Ctrl+\, Ctrl+T).
    cx.bind_keys([
        KeyBinding::new("ctrl-k ctrl-k", ToggleBookmark, None),
        KeyBinding::new("ctrl-k ctrl-n", NextBookmark, None),
        KeyBinding::new("ctrl-k ctrl-p", PreviousBookmark, None),
        KeyBinding::new("ctrl-shift-k ctrl-shift-n", NextBookmarkInFolder, None),
        KeyBinding::new("ctrl-shift-k ctrl-shift-p", PreviousBookmarkInFolder, None),
        KeyBinding::new("ctrl-k ctrl-l", ClearBookmarks, None),
        KeyBinding::new("ctrl-k ctrl-w", ShowBookmarks, None),
        KeyBinding::new("ctrl-\\ ctrl-t", ShowTaskList, None),
        KeyBinding::new("ctrl-\\ t", ShowTaskList, None),
    ]);
    // In the terminal, these combinations belong to the running program.
    let keys =
        ["ctrl-s", "ctrl-w", "ctrl-p", "ctrl-t", "ctrl-q", "ctrl-g", "alt-left", "alt-right"];
    cx.bind_keys(keys.map(|key| KeyBinding::new(key, NoAction, Some("Terminal"))));
}
