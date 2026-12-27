//! An editor tab.

mod data;
mod metadata;
mod minimap;
mod overview;
pub(super) use overview::line_bytes;
mod quick;
mod snippets;

use std::{ffi::OsStr, ops::Range, path::PathBuf, rc::Rc, time::Duration};

use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{
    App, AppContext as _, Context, DispatchPhase, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyUpEvent, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render, ScrollEvent,
    SharedString, Styled as _, Subscription, Window, canvas,
    component::{
        ActiveTheme as _, Icon, Sizable as _, Theme,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{
            self, Editor, EditorState, GutterColumn, InputEvent, InputHitArea,
            LineDecorationCollection, RopeExt as _, TabSize, default_context_menu,
        },
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use jiff::Zoned;
use lsp_types::{Position, Range as LspRange, TextEdit};
use olaria_core::{
    config::settings::EditorOptions,
    editing::{
        document::Document,
        editorconfig::EditorStyle,
        edits::{self, PositionEdit},
        line_ops::Sel,
    },
    http,
    language::{
        metadata_source::{self, MetadataSource},
        refactoring::Refactoring,
    },
};

pub use minimap::{Geometry, geometry, scroll_for};
pub use overview::OverviewLines;
pub use quick::FindElsewhere;

use super::{
    QuickScope,
    blame::BlameState,
    changes::Changes,
    guides,
    lens::LensState,
    multi_edit::CursorMemory,
    peek::{CodeTop, Peek, Strip},
    refactoring::{RefactorRequest, RefactoringState},
    response::SendMarks,
    semantic::SemanticState,
    signature_help::SignatureState,
    split::Split,
    visuals::{SCAN_DELAY, Visuals},
};
use crate::{
    actions::{
        BreakpointCommand, ChangeBreakpoint, Chord, CollapseCurrentRegion, CollapseToDefinitions,
        CompareWithUnmodified, ExpandCurrentRegion, FindNext, FindPrevious, FindReferences,
        GoToBase, GoToImplementation, GoToMatchingBrace, GoToTypeDefinition, HideSelection,
        HoldInlayHints, MenuChord, NextReference, PeekDefinition, PreviousReference, RenameSymbol,
        RunToLine, ShowFileHistory, ShowLensReferences, ShowSelectionHistory, ShowTypeHierarchy,
        StepIntoCall, StopHidingCurrent, StopOutlining, ToggleAllOutlining, ToggleColumnGuide,
        ToggleOutliningExpansion, ToggleWordWrap,
    },
    assets::AppIcon,
    theme::{code_size, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentEvent {
    /// The tab became the one that receives commands.
    Activated,
    /// The dock brought the tab to the front of its group, which is not using it.
    Shown,
    CloseRequested,
    Edited,
    /// Show another place in the code, like a symbol's definition.
    Open(PathBuf, (u32, u32)),
    /// A refactoring, which may go beyond this file.
    Refactor(RefactorRequest),
    /// Click in the gutter, next to this line, starting at 0.
    GutterClicked(usize),
    /// "Preparar alteração" in the margin, with the lines of the text, starting at 1.
    StageLines(Range<usize>),
    /// A peek inside this tab shows this code.
    PeekShown(Entity<DocumentPanel>),
    /// The peeked file, without a tab, was edited in the peek.
    PeekEdited,
    /// "Promover para documento": the peek becomes a tab at this place.
    PeekPromoted(PathBuf, (u32, u32)),
    /// Something to do from the balloon of a CodeLens.
    ShowCommit(olaria_core::vcs::git::Commit),
    /// The details of a commit, in "Repositório Git".
    CommitDetails(String),
    /// The file has conflicts and should go to the merge editor.
    OpenMerge,
    /// "Anotar a revisão anterior".
    OpenRevision(olaria_core::vcs::git::Revision),
    RunTests(Vec<olaria_core::dotnet::testing::TestId>),
    /// How to resolve what stopped autosave.
    Resolve(ConflictChoice),
    /// Zoom the code in or out with the mouse wheel.
    Zoom(bool),
    /// The preview tab became a normal one, because it was edited.
    Promoted,
    /// Regions were collapsed or expanded; the session keeps them.
    FoldsChanged,
    /// The quick bar went past this file's last match in a search of many files.
    FindElsewhere(FindElsewhere),
    /// The cursor moved, by typing, a click or a command.
    CursorMoved,
    /// `Alt+F1` was pressed or released: the inlay hints show while it is held.
    HoldHints(bool),
    /// "Prévia lado a lado" of a Markdown file.
    MarkdownPreview,
    /// An edit replaced `removed` lines from `line` (starting at 0) with `added` lines.
    LinesChanged {
        line: u32,
        removed: u32,
        added: u32,
    },
    /// "Replace all" of the quick bar in many files, which goes through the preview.
    ReplaceInFiles {
        query: olaria_core::editing::search::SearchQuery,
        replacement: String,
        scope: QuickScope,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    Compare,
    UseDisk,
    KeepMine,
}

/// Why autosave stopped in this tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveProblem {
    ChangedOnDisk,
    Failed(SharedString),
}

pub struct DocumentPanel {
    document: Document,
    pub(super) editor: Entity<EditorState>,
    pub(super) visuals: Visuals,
    /// Where the last right click was, to know the column of "Adicionar guia nesta coluna".
    menu_position: Option<Point<Pixels>>,
    /// Text that is on disk, to know whether there are changes to save.
    saved: SharedString,
    dirty: bool,
    problem: Option<SaveProblem>,
    saved_at: Option<Zoned>,
    /// Send buttons in the gutter of an `.http` file.
    send_marks: Option<LineDecorationCollection>,
    style: EditorStyle,
    pub(super) tab: TabState,
    /// The second editor of "Dividir", below the first.
    pub(super) split: Option<Split>,
    /// Created the first time the user searches in the tab.
    quick: Option<quick::QuickBar>,
    pub(super) cursor_memory: CursorMemory,
    /// Selections before a `Ctrl+Alt` press, restored with a new cursor if the press was a click.
    ctrl_alt_press: Option<Vec<Sel>>,
    /// Marks on the scrollbar.
    overview: overview::Overview,
    /// What differs from the staged version, in the margin.
    pub(super) changes: Changes,
    /// Lines colored by the last run with coverage.
    pub(super) coverage_marks: Option<gpui_kit::component::input::RangeDecorationCollection>,
    minimap: minimap::Minimap,
    pub(super) outline: super::outline::Outline,
    /// Lines of the text before the last edit, to tell the navigation history what moved.
    line_count: u32,
    /// The fields of the snippet being filled.
    snippet: Option<snippets::SnippetState>,
    /// "Inserir trecho", "Envolver com" or the clipboard history, next to the cursor.
    snippet_popup: Option<snippets::SnippetPopup>,
    /// The JSON, YAML, XML or Markdown editor of the file and the bar above the text.
    data: Option<data::DataParts>,
    pub(super) semantic: SemanticState,
    pub(super) signature: SignatureState,
    pub(super) refactoring: RefactoringState,
    pub(super) peek: Option<Peek>,
    /// The settings of a breakpoint, below its line.
    pub(super) strip: Option<Strip>,
    /// The line where the program is stopped here, and its calls.
    calls: (usize, Vec<String>),
    pub(super) lens: LensState,
    pub(super) blame: BlameState,
    /// Git waits for its conflicts to be solved.
    conflicted: bool,
    /// Whether the C# server can take the commands that go through the code.
    navigable: Option<Navigable>,
    pub(super) code_top: CodeTop,
    /// Drawn over the code, as the DataTips.
    over_code: Vec<gpui_kit::AnyView>,
    /// `Alt+F1` is down in this tab.
    holding_hints: bool,
    /// Set when the C# server wrote the file to show code that is not in the solution. It cannot
    /// be edited.
    metadata: Option<MetadataSource>,
    _subscriptions: [Subscription; 3],
}

type Navigable = Rc<dyn Fn(&App) -> bool>;

/// How the document's tab looks and behaves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TabState {
    pub pinned: bool,
    /// Opened with a single click: italic, on the right, replaced by the next preview.
    pub preview: bool,
    /// How many tabs show this document ("Nova Janela" adds one).
    pub views: usize,
    /// Index of the project the file is in, for "Colorir abas por projeto".
    pub project: Option<usize>,
}

impl EventEmitter<DocumentEvent> for DocumentPanel {}
impl EventEmitter<PanelEvent> for DocumentPanel {}

impl DocumentPanel {
    pub fn new(
        document: Document,
        text: String,
        style: EditorStyle,
        options: &EditorOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let metadata = metadata_source::describe(document.path(), &text);
        let saved = SharedString::from(text);
        let language = language_of(&document);
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .soft_wrap(false)
                // Olaria's own bar takes Ctrl+F and Ctrl+H, with regex and scopes.
                .searchable(false)
                .tab_size(TabSize { tab_size: style.indent, hard_tabs: style.use_tabs })
                .default_value(saved.clone())
        });
        let subscriptions =
            [
                cx.subscribe_in(&editor, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::Change if this.undo_metadata_edit(window, cx) => {}
                        InputEvent::Change => {
                            if this.tab.preview {
                                this.tab.preview = false;
                                cx.emit(DocumentEvent::Promoted);
                            }
                            this.schedule_scan(SCAN_DELAY, cx);
                            this.semantic_after_edit(cx);
                            this.signature_after_edit(cx);
                            this.refactorings_after_change(true, cx);
                            this.schedule_outline(cx);
                            this.report_lines_changed(cx);
                            this.lens_after_edit(cx);
                            this.blame_after_edit(cx);
                            this.update_dirty(cx);
                            this.update_send_marks(cx);
                            this.schedule_overview(cx);
                            this.schedule_changes(cx);
                            this.schedule_minimap_after_edit(cx);
                            cx.emit(DocumentEvent::Edited);
                        }
                        InputEvent::Focus => cx.emit(DocumentEvent::Activated),
                        InputEvent::Blur => {
                            this.close_signature(cx);
                            this.hold_hints(false, cx);
                        }
                        InputEvent::PressEnter { .. } => {}
                    }
                }),
                // There is no cursor event; the editor only reports that something changed.
                cx.observe(&editor, |this, _, cx| {
                    this.on_editor_notified(cx);
                    this.refactorings_after_change(false, cx);
                    this.semantic_after_scroll(cx);
                    this.ask_uses(cx);
                    this.blame_after_move(cx);
                    this.update_cursor_mark(cx);
                    this.sync_fold_candidates(cx);
                    this.report_folds(cx);
                    cx.notify();
                }),
                cx.observe_global::<Theme>(|this, cx| this.refresh_semantic(cx)),
            ];
        let overview = overview::Overview::new(&editor, cx);
        let changes = Changes::new(&editor, cx);
        let mut this = Self {
            overview,
            changes,
            coverage_marks: None,
            minimap: minimap::Minimap::new(),
            visuals: Visuals::new(language, style.column_guides()),
            menu_position: None,
            send_marks: None,
            style,
            tab: TabState { views: 1, ..TabState::default() },
            split: None,
            quick: None,
            cursor_memory: CursorMemory::default(),
            ctrl_alt_press: None,
            outline: super::outline::Outline::new(),
            line_count: saved.lines().count().max(1) as u32,
            snippet: None,
            snippet_popup: None,
            data: None,
            semantic: SemanticState::new(),
            signature: SignatureState::new(saved.len()),
            refactoring: RefactoringState::default(),
            peek: None,
            strip: None,
            calls: Default::default(),
            lens: LensState::new(),
            blame: BlameState::new(),
            conflicted: false,
            navigable: None,
            code_top: CodeTop::default(),
            over_code: Vec::new(),
            holding_hints: false,
            metadata,
            document,
            editor,
            saved,
            dirty: false,
            problem: None,
            saved_at: None,
            _subscriptions: subscriptions,
        };
        this.update_send_marks(cx);
        this.set_visual_options(options, window, cx);
        this.load_head(cx);
        this.load_index(cx);
        this.init_outline(cx);
        this
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    /// The file was renamed: the tab keeps its text, cursor and undo history under the new name.
    pub fn set_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.document.set_path(path);
        cx.emit(PanelEvent::LayoutChanged);
        cx.notify();
    }

    /// Something to draw over the code, like what the debugger shows.
    pub fn add_over_code(&mut self, view: impl Into<gpui_kit::AnyView>, cx: &mut Context<Self>) {
        self.over_code.push(view.into());
        cx.notify();
    }

    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// Another editor of the same text, for "Dividir" and "Nova Janela", kept in step with this
    /// one. The subscriptions keep the two linked; drop them to unlink.
    pub fn new_view_editor<T: 'static>(
        this: &Entity<Self>,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> (Entity<EditorState>, [Subscription; 2]) {
        let parts = this.read(cx).view_parts(cx);
        Self::build_view_editor(parts, window, cx)
    }

    /// What a new editor for this document needs, read without the entity (so it also works while
    /// the document is being updated).
    pub(super) fn view_parts(&self, cx: &App) -> ViewParts {
        ViewParts {
            source: self.editor.clone(),
            text: self.editor.read(cx).value(),
            language: language_of(&self.document),
            style: self.style.clone(),
        }
    }

    pub(super) fn build_view_editor<T: 'static>(
        parts: ViewParts,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> (Entity<EditorState>, [Subscription; 2]) {
        let ViewParts { source, text, language, style } = parts;
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .soft_wrap(false)
                .tab_size(TabSize { tab_size: style.indent, hard_tabs: style.use_tabs })
                .default_value(text)
        });
        let links = super::mirror::link(&source, &editor, window, cx);
        (editor, links)
    }

    pub fn tab(&self) -> TabState {
        self.tab
    }

    pub fn is_preview(&self) -> bool {
        self.tab.preview
    }

    pub fn is_pinned(&self) -> bool {
        self.tab.pinned
    }

    pub fn set_tab(&mut self, tab: TabState, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.notify();
    }

    pub fn text(&self, cx: &App) -> SharedString {
        self.editor.read(cx).value()
    }

    pub fn problem(&self) -> Option<&SaveProblem> {
        self.problem.as_ref()
    }

    pub fn set_problem(&mut self, problem: Option<SaveProblem>, cx: &mut Context<Self>) {
        self.problem = problem;
        cx.notify();
    }

    /// Time of the last save since the tab was opened.
    pub fn saved_at(&self) -> Option<&Zoned> {
        self.saved_at.as_ref()
    }

    /// The text on disk, as last read or saved.
    pub(super) fn saved_text(&self) -> SharedString {
        self.saved.clone()
    }

    pub(super) fn style(&self) -> &EditorStyle {
        &self.style
    }

    pub fn set_navigable(&mut self, navigable: Navigable) {
        self.navigable = Some(navigable);
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn name(&self) -> SharedString {
        let path = self.document.path();
        path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned().into()
    }

    /// The tab's title: the name, numbered when "Nova Janela" opened more tabs of it.
    pub fn title(&self) -> SharedString {
        let title = || olaria_core::editing::tab_order::view_title(&self.name(), 1, self.tab.views);
        self.metadata_title().unwrap_or_else(|| title().into())
    }

    /// Replaces the text without marking it as saved. Used to restore what was being edited.
    pub fn restore_unsaved(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| editor.replace_all(text, window, cx));
        self.update_dirty(cx);
        cx.emit(DocumentEvent::Edited);
    }

    /// Applies edits given as byte offsets of the current text, keeping the cursor at the same place in the code.
    pub fn apply_edits(
        &mut self,
        mut edits: Vec<(Range<usize>, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if edits.is_empty() {
            return;
        }
        // From end to start, so one edit does not shift the positions of the following ones.
        edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
        self.editor.update(cx, |editor, cx| {
            let mut cursor = editor.cursor();
            for (range, new_text) in edits {
                if range.end <= cursor {
                    cursor = cursor - range.len() + new_text.len();
                } else if range.start < cursor {
                    cursor = range.start;
                }
                let text = editor.text();
                let range = LspRange::new(
                    text.offset_to_position(range.start),
                    text.offset_to_position(range.end),
                );
                editor.apply_lsp_edits(&vec![TextEdit { range, new_text }], window, cx);
            }
            editor.set_selected_range(cursor..cursor, cx);
        });
        self.after_edit(cx);
    }

    /// A `Ctrl+Alt` press without a drag adds a cursor to the ones there were.
    fn finish_ctrl_alt_click(&mut self, cx: &mut Context<Self>) {
        let Some(mut before) = self.ctrl_alt_press.take() else { return };
        let now = self.selections(cx);
        if let [cursor] = now.as_slice()
            && cursor.is_empty()
        {
            before.push(*cursor);
            let ranges = before.iter().map(|sel| (sel.range(), sel.head < sel.anchor)).collect();
            self.editor.update(cx, |editor, cx| editor.set_selections(ranges, cx));
        }
    }

    pub(super) fn after_edit(&mut self, cx: &mut Context<Self>) {
        self.update_dirty(cx);
        cx.emit(DocumentEvent::Edited);
    }

    /// Edits with positions from the language server.
    pub fn apply_position_edits(
        &mut self,
        edits: &[PositionEdit],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edits = edits::to_byte_edits(&self.text(cx), edits);
        self.apply_edits(edits, window, cx);
    }

    pub fn set_diagnostics(&mut self, items: Vec<lsp_types::Diagnostic>, cx: &mut Context<Self>) {
        self.set_overview_diagnostics(&items, cx);
        self.editor.update(cx, |editor, cx| {
            let text = editor.text().clone();
            if let Some(diagnostics) = editor.diagnostics_mut() {
                diagnostics.reset(&text);
                diagnostics.extend(items);
            }
            cx.notify();
        });
    }

    /// Applies the `.editorconfig` rules that take effect on save.
    pub fn apply_style(
        &mut self,
        style: &EditorStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(line_ending) = style.line_ending {
            self.document.set_line_ending(line_ending);
        }
        let fixes = style.fixes(&self.text(cx));
        let edits = fixes.into_iter().map(|(range, text)| (range, text.to_owned())).collect();
        self.apply_edits(edits, window, cx);
    }

    /// Moves the cursor to a line and column, starting at 0, and scrolls to it.
    pub fn go_to(
        &mut self,
        (line, column): (u32, u32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = Position::new(line, column);
        self.editor.update(cx, |editor, cx| editor.set_cursor_position(position, window, cx));
    }

    /// Lines of the text, for "Ir para linha".
    pub fn line_count(&self, cx: &App) -> u32 {
        self.editor.read(cx).text().lines_len() as u32
    }

    /// Guesses which lines an edit added or removed, from the line count and the cursor: enough
    /// to keep the places of "Navegar para trás" on their lines.
    fn report_lines_changed(&mut self, cx: &mut Context<Self>) {
        let (lines, cursor) = {
            let editor = self.editor.read(cx);
            (editor.text().lines_len() as u32, editor.cursor_position().line)
        };
        let before = std::mem::replace(&mut self.line_count, lines);
        let event = match lines.cmp(&before) {
            std::cmp::Ordering::Equal => return,
            std::cmp::Ordering::Greater => {
                let added = lines - before;
                DocumentEvent::LinesChanged {
                    line: cursor.saturating_sub(added),
                    removed: 0,
                    added,
                }
            }
            std::cmp::Ordering::Less => {
                DocumentEvent::LinesChanged { line: cursor, removed: before - lines, added: 0 }
            }
        };
        if let DocumentEvent::LinesChanged { line, removed, added } = event {
            self.move_lenses(line, removed, added, cx);
            self.move_blame(line, removed, added);
            self.move_peek(line, removed, added, cx);
        }
        cx.emit(event);
    }

    /// The lines of the selection, starting at 0; without one, the line of the cursor.
    pub fn selected_lines(&self, cx: &App) -> std::ops::Range<u32> {
        let editor = self.editor.read(cx);
        let selection = editor.selected_range();
        let text = editor.text();
        let line = |offset| text.offset_to_position(offset).line;
        let (first, last) = (line(selection.start), line(selection.end));
        // A selection that ends at the start of a line does not have it.
        let is_whole = last > first && text.line_start_offset(last as usize) == selection.end;
        first..if is_whole { last } else { last + 1 }
    }

    pub fn word_at_cursor(&self, cx: &App) -> String {
        let editor = self.editor.read(cx);
        editor.text().word_at(editor.cursor())
    }

    /// Indent width and whether it uses tabs.
    pub fn indent(&self, cx: &App) -> (usize, bool) {
        let tab = self.editor.read(cx).indent_tab_size();
        (tab.tab_size, tab.hard_tabs)
    }

    /// Cursor line and column, starting at 1.
    pub fn cursor(&self, cx: &App) -> (u32, u32) {
        let position = self.editor.read(cx).cursor_position();
        (position.line + 1, position.character + 1)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| editor.focus(window, cx));
    }

    /// Records that `text` was saved. The user may have typed more during the save.
    pub fn mark_saved(&mut self, document: Document, text: SharedString, cx: &mut Context<Self>) {
        self.saved_at = Some(Zoned::now());
        self.set_saved(document, text, cx);
    }

    fn set_saved(&mut self, document: Document, text: SharedString, cx: &mut Context<Self>) {
        self.document = document;
        self.saved = text;
        self.problem = None;
        self.update_dirty(cx);
        // A save can follow a commit made outside: Git's version is read again.
        self.load_head(cx);
        self.load_index(cx);
        self.refresh_blame(Duration::ZERO, cx);
    }

    /// Discards the text being edited and shows what is on disk.
    pub fn replace(
        &mut self,
        document: Document,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = SharedString::from(text);
        self.editor.update(cx, |editor, cx| editor.set_value(text.clone(), window, cx));
        self.set_saved(document, text, cx);
        cx.emit(DocumentEvent::Edited);
    }

    pub fn is_http(&self) -> bool {
        let extension = self.document.path().extension();
        extension.is_some_and(|extension| extension == "http" || extension == "rest")
    }

    fn update_send_marks(&mut self, cx: &mut Context<Self>) {
        if !self.is_http() {
            return;
        }
        let marks = Rc::new(SendMarks(http::parse(&self.text(cx))));
        match &self.send_marks {
            Some(collection) => collection.set_provider(marks, cx),
            None => {
                let collection = self
                    .editor
                    .update(cx, |editor, cx| editor.create_line_decorations_collection(marks, cx));
                self.send_marks = Some(collection);
            }
        }
    }

    fn render_problem(
        &self,
        problem: &SaveProblem,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_conflict = *problem == SaveProblem::ChangedOnDisk;
        let message = match problem {
            SaveProblem::ChangedOnDisk => {
                "Outro programa mudou este arquivo. O salvamento automático está em pausa até você \
                 escolher."
                    .into()
            }
            SaveProblem::Failed(error) => format!("Não foi possível salvar: {error}"),
        };
        let choose = |id: &'static str, label: &'static str, choice: ConflictChoice| {
            Button::new(id)
                .small()
                .label(label)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(DocumentEvent::Resolve(choice))))
        };
        h_flex()
            .flex_none()
            .px_3()
            .py_1p5()
            .gap_2()
            .bg(cx.theme().warning.opacity(0.14))
            .border_b_1()
            .border_color(cx.theme().border)
            .child(Icon::new(AppIcon::Warning).text_color(cx.theme().warning))
            .child(div().flex_1().min_w_0().child(message))
            .when(is_conflict, |bar| {
                bar.child(choose("compare", "Ver a diferença", ConflictChoice::Compare).outline())
                    .child(choose("use-disk", "Usar a do disco", ConflictChoice::UseDisk).outline())
            })
            .child(match is_conflict {
                true => choose("keep-mine", "Manter a minha", ConflictChoice::KeepMine).primary(),
                false => choose("retry", "Tentar de novo", ConflictChoice::KeepMine).primary(),
            })
    }

    pub fn set_conflicted(&mut self, conflicted: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.conflicted, conflicted) != conflicted {
            cx.notify();
        }
    }

    fn render_conflicted(cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let warning = cx.theme().warning;
        h_flex()
            .flex_none()
            .px_3()
            .py_1p5()
            .gap_2()
            .bg(warning.opacity(0.14))
            .border_b_1()
            .border_color(cx.theme().border)
            .child(Icon::new(AppIcon::Merge).text_color(warning))
            .child(div().flex_1().min_w_0().child("Este arquivo tem conflitos."))
            .child(
                Button::new("open-merge")
                    .primary()
                    .small()
                    .label("Abrir editor de mesclagem")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DocumentEvent::OpenMerge))),
            )
    }

    /// `Alt+F1` shows the inlay hints while held.
    fn hold_hints(&mut self, holding: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.holding_hints, holding) != holding {
            cx.emit(DocumentEvent::HoldHints(holding));
        }
    }

    fn update_dirty(&mut self, cx: &mut Context<Self>) {
        let rope = self.editor.read(cx).text();
        self.dirty = rope.len() != self.saved.len() || *rope != *self.saved;
        if !self.dirty {
            // Nothing left to save.
            self.problem = None;
        }
        cx.notify();
    }
}

pub(super) fn language_of(document: &Document) -> &'static str {
    match document.path().extension().and_then(OsStr::to_str) {
        Some("cs" | "csx") => "csharp",
        Some("json") => "json",
        // shortcut: no highlighting for the C# inside pages; that would need a Razor grammar.
        Some("razor" | "cshtml" | "html" | "htm") => "html",
        // XML is similar enough for the HTML highlighting to work.
        Some("xml" | "csproj" | "fsproj" | "vbproj" | "props" | "targets" | "slnx" | "config") => {
            "html"
        }
        Some("css" | "scss") => "css",
        Some("js" | "mjs" | "cjs" | "jsx") => "javascript",
        Some("ts" | "tsx") => "typescript",
        Some("md") => "markdown",
        Some("sql") => "sql",
        Some("yml" | "yaml") => "yaml",
        _ => "text",
    }
}

impl BasePanel for DocumentPanel {
    fn panel_name(&self) -> &'static str {
        "document"
    }

    /// The dock closes without asking. Here closing goes through the title button, which asks for confirmation.
    fn closable(&self, _: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        if active {
            cx.emit(DocumentEvent::Shown);
        }
    }
}

impl Panel for DocumentPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.metadata_title().unwrap_or_else(|| self.name());
        h_flex()
            .gap_1p5()
            .child(name.clone())
            .when(self.dirty, |title| {
                title.child(div().size(ui(7.)).rounded_full().bg(cx.theme().primary))
            })
            .child(
                // Without this, clicking the button also selects or drags the tab.
                div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                    Button::new("close")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                        .tooltip("Fechar (Ctrl+W)")
                        .accessibility_label(match self.dirty {
                            true => format!("Fechar {name}, com alterações não salvas"),
                            false => format!("Fechar {name}"),
                        })
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(DocumentEvent::CloseRequested);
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

impl Focusable for DocumentPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for DocumentPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lenses = self.render_lenses(window, cx);
        let (blame_width, blame) = (self.blame_width(cx), self.render_blame_column(cx));
        let inline_blame = self.render_inline_blame(cx);
        let editor = self.editor.clone();
        let this = cx.entity();
        let bar = self.quick_find().cloned();
        let sticky = self.render_sticky(cx);
        let root = self.on_advanced_actions(v_flex(), cx);
        let root = self.on_snippet_actions(root, cx);
        let root = self.on_change_actions(root, cx);
        let root = self.on_data_actions(root, cx);
        let root = self.on_signature_actions(root, cx);
        let popup = self.render_snippet_popup(cx);
        let signature = self.render_signature(cx);
        let rename = self.render_rename(cx);
        let context = format!("{} {}", self.snippet_key_context(), self.signature_key_context(cx));
        root.size_full()
            .key_context(context.trim_end())
            .children(popup)
            .children(signature)
            .children(rename)
            .on_action(cx.listener(|this, _: &HoldInlayHints, _, cx| this.hold_hints(true, cx)))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, cx| {
                if event.keystroke.key == "f1" {
                    this.hold_hints(false, cx);
                }
            }))
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                if !event.modifiers.alt {
                    this.hold_hints(false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &input::Search, window, cx| {
                this.open_quick_find(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &input::Replace, window, cx| {
                this.open_quick_find(true, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &FindNext, window, cx| this.find_next(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &FindPrevious, window, cx| {
                this.find_next(false, window, cx);
            }))
            .children(self.problem.clone().map(|problem| self.render_problem(&problem, cx)))
            .children(self.render_metadata_strip(cx))
            .children(self.conflicted.then(|| Self::render_conflicted(cx)))
            .children(self.data_header())
            .on_action(cx.listener(|this, _: &GoToMatchingBrace, window, cx| {
                this.go_to_pair(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextReference, window, cx| {
                this.step_reference(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousReference, window, cx| {
                this.step_reference(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowLensReferences, _, cx| {
                this.show_lens_references(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleWordWrap, window, cx| {
                this.toggle_word_wrap(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleOutliningExpansion, _, cx| {
                this.toggle_outlining_expansion(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleAllOutlining, _, cx| {
                this.toggle_all_outlining(cx);
            }))
            .on_action(cx.listener(|this, _: &CollapseToDefinitions, _, cx| {
                this.collapse_to_definitions(cx);
            }))
            .on_action(cx.listener(|this, _: &CollapseCurrentRegion, _, cx| {
                this.set_current_region(true, cx);
            }))
            .on_action(cx.listener(|this, _: &ExpandCurrentRegion, _, cx| {
                this.set_current_region(false, cx);
            }))
            .on_action(cx.listener(|this, _: &HideSelection, _, cx| this.hide_selection(cx)))
            .on_action(cx.listener(|this, _: &StopHidingCurrent, _, cx| {
                this.stop_hiding_current(cx);
            }))
            .on_action(cx.listener(|this, _: &StopOutlining, _, cx| this.toggle_outlining(cx)))
            .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                if event.button == MouseButton::Right {
                    this.menu_position = Some(event.position);
                }
                let hit = editor.read(cx).hit_test(event.position);
                let modifiers = event.modifiers;
                // In Visual Studio, Ctrl+Alt+click adds a cursor; the kit starts a block on Linux.
                // The block still starts, for a drag; a plain click gets the cursor on release.
                if event.button == MouseButton::Left
                    && modifiers.control
                    && modifiers.alt
                    && !modifiers.shift
                    && hit.is_some_and(|hit| matches!(hit.area, InputHitArea::Text { .. }))
                {
                    this.ctrl_alt_press = Some(this.selections(cx));
                }
                if let Some(hit) = hit
                    && event.button == MouseButton::Left
                    && let InputHitArea::Gutter { column, .. } = hit.area
                    // The code folding column has its own click.
                    && column != Some(GutterColumn::FoldIcons)
                    // Nor the lines left for a peek.
                    && !hit.spacer
                    && let Some(row) = hit.row
                {
                    cx.stop_propagation();
                    // The bars of what changed have their own strip.
                    let is_mark = column == Some(GutterColumn::Decorations);
                    if !(is_mark && this.click_change(row, window, cx)) {
                        cx.emit(DocumentEvent::GutterClicked(row));
                    }
                }
            }))
            .child(
                // Before the editor, which would otherwise scroll the text along with the zoom.
                canvas(|bounds: gpui_kit::Bounds<Pixels>, _, _| bounds, {
                    let this = this.clone();
                    move |_, bounds: gpui_kit::Bounds<Pixels>, window: &mut Window, _: &mut App| {
                        let panel = this.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                panel.update(cx, |panel, cx| panel.finish_ctrl_alt_click(cx));
                            }
                        });
                        window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                            let is_zoom = phase == DispatchPhase::Capture
                                && event.modifiers.control
                                && bounds.contains(&event.position);
                            let delta = event.delta.pixel_delta(px(1.)).y;
                            if is_zoom {
                                cx.stop_propagation();
                                if delta != px(0.) {
                                    let zoom = DocumentEvent::Zoom(delta > px(0.));
                                    this.update(cx, |_, cx| cx.emit(zoom));
                                }
                            }
                        });
                    }
                })
                .absolute()
                .size_full(),
            )
            .map(|panel| match &self.split {
                Some(split) => panel.child({
                    let over = div().absolute().size_full().children(lenses);
                    split.render(
                        &self.editor,
                        over.child(self.render_peek(cx)).children(self.over_code.clone()),
                        cx,
                    )
                }),
                None => panel.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .pl(blame_width)
                        .child(
                            // Without this, the editor would use the input fields' border, too strong for a panel.
                            Editor::new(&self.editor)
                                .h_full()
                                .readonly(self.metadata.is_some())
                                .text_size(code_size(cx))
                                .border_color(cx.theme().border)
                                .context_menu({
                                    let panel = this.downgrade();
                                    move |menu, window, cx| {
                                        let Some(panel) = panel.upgrade() else { return menu };
                                        panel.read(cx).context_menu(menu, window, cx)
                                    }
                                }),
                        )
                        .child(
                            // After the editor: guides and wrap marks go over the code.
                            canvas(
                                move |_, window, cx| {
                                    let width = guides::char_width(window, cx);
                                    let panel = this.read(cx);
                                    let wrap_marks =
                                        panel.word_wrap() && panel.visual_options().wrap_glyphs;
                                    let editor = panel.editor.read(cx);
                                    guides::measure(
                                        editor,
                                        panel.column_guides(),
                                        wrap_marks,
                                        width,
                                    )
                                },
                                |_, overlay, window, cx| guides::paint(&overlay, window, cx),
                            )
                            .absolute()
                            .size_full(),
                        )
                        .children(lenses)
                        .children(inline_blame)
                        .child(self.render_peek(cx))
                        .children(self.over_code.clone())
                        .children(blame)
                        .children(sticky)
                        // Clear of the scrollbar, with its marks.
                        .children(
                            bar.map(|bar| div().absolute().top_1().right(ui(22.)).child(bar)),
                        ),
                ),
            })
    }
}

/// The editor of a document, as drawn in a tab.
pub(super) fn code_editor(editor: &Entity<EditorState>, cx: &App) -> Editor {
    // Without this, the editor would use the input fields' border, too strong for a panel.
    Editor::new(editor).h_full().text_size(code_size(cx)).border_color(cx.theme().border)
}

/// The menu of C# code, in the order of Visual Studio's.
fn code_context_menu(
    menu: NativeMenu,
    capabilities: gpui_kit::base::input::InputContextMenuCapabilities,
    refactorings: &[Refactoring],
    row: Option<usize>,
    calls: &(usize, Vec<String>),
) -> NativeMenu {
    let editable = !capabilities.is_disabled() && !capabilities.is_readonly();
    let mut menu = menu
        .menu("Ações Rápidas", Box::new(input::ToggleCodeActions))
        .menu("Renomear Símbolo", Box::new(RenameSymbol));
    // This menu has no submenus, so it shows only what the server offers here; Editar › Refatorar
    // has them all.
    for refactoring in refactorings {
        let action = MenuChord(Chord::Refactor(*refactoring));
        menu = menu.menu(refactoring.label(), Box::new(action));
    }
    menu = menu.separator();
    if let Some(row) = row {
        menu = menu.menu("Executar até o Cursor", Box::new(RunToLine(row)));
        // Where the program is stopped: which one of the calls to go into.
        let calls = calls.1.iter().enumerate().filter(|_| calls.0 == row);
        for (index, name) in calls {
            menu = menu.menu(format!("Entrar em {name}"), Box::new(StepIntoCall(index)));
        }
        menu = menu.separator();
    }
    menu.menu("Ir para Definição", Box::new(input::GoToDefinition))
        .menu("Espiar Definição", Box::new(PeekDefinition))
        .menu("Ir para Implementação", Box::new(GoToImplementation))
        .menu("Ir para Base", Box::new(GoToBase))
        .menu("Ir para Definição de Tipo", Box::new(GoToTypeDefinition))
        .menu("Localizar Todas as Referências", Box::new(FindReferences))
        // The menu would show only the first key of the chord.
        .menu("Exibir Hierarquia de Chamadas", Box::new(MenuChord(Chord::CallHierarchy)))
        .menu("Exibir Hierarquia de Tipos", Box::new(ShowTypeHierarchy))
        .separator()
        .menu_with_disabled(
            "Recortar",
            !(editable && capabilities.is_copyable()),
            Box::new(input::Cut),
        )
        .menu_with_disabled("Copiar", !capabilities.is_copyable(), Box::new(input::Copy))
        .menu_with_disabled("Colar", !editable, Box::new(input::Paste))
        .separator()
        .menu("Selecionar tudo", Box::new(input::SelectAll))
}

pub(super) struct ViewParts {
    source: Entity<EditorState>,
    text: SharedString,
    language: &'static str,
    style: EditorStyle,
}

impl DocumentPanel {
    pub fn set_calls(&mut self, line: usize, calls: Vec<String>) {
        self.calls = (line, calls);
    }

    /// The menu of the margin.
    fn breakpoint_menu(&self, menu: NativeMenu, line: usize) -> NativeMenu {
        let item = |menu: NativeMenu, label: &'static str, command| {
            menu.menu(label, Box::new(ChangeBreakpoint { line, command }))
        };
        let Some(enabled) = self.breakpoint_state(line) else {
            let menu = item(menu, "Inserir ponto de interrupção", BreakpointCommand::Toggle);
            return item(menu, "Inserir ponto com condição...", BreakpointCommand::Settings);
        };
        let state = if enabled { "Desabilitar ponto" } else { "Habilitar ponto" };
        let menu = item(menu, "Excluir ponto de interrupção", BreakpointCommand::Toggle);
        let menu = item(menu, state, BreakpointCommand::Enable).separator();
        let menu = item(menu, "Condições e ações...", BreakpointCommand::Settings);
        item(menu, "Editar rótulos...", BreakpointCommand::Labels)
    }

    /// The editor's usual menu and, in the empty area after a line, the column guide items.
    fn context_menu(&self, menu: NativeMenu, window: &Window, cx: &App) -> NativeMenu {
        let editor = self.editor.read(cx);
        if let Some((InputHitArea::Gutter { .. }, Some(row))) =
            editor.context_menu_hit().map(|hit| (hit.area, hit.row))
            && self.document.path().extension().is_some_and(|it| it == "cs")
        {
            return self.breakpoint_menu(menu, row);
        }
        let mut menu = match self.navigable.as_ref().is_some_and(|ready| ready(cx)) {
            true => code_context_menu(
                menu,
                editor.context_menu_capabilities(),
                self.offered_refactorings(),
                editor.context_menu_hit().and_then(|hit| hit.row),
                &self.calls,
            ),
            false => default_context_menu(menu, editor.context_menu_capabilities()),
        };
        if self.is_dirty() {
            menu = menu
                .separator()
                .menu("Comparar com a versão salva", Box::new(crate::actions::CompareWithSaved));
        }
        menu = menu
            .separator()
            .menu("Blame (Anotar)", Box::new(MenuChord(Chord::Blame)))
            .menu("Exibir Histórico do Arquivo", Box::new(ShowFileHistory))
            .menu("Exibir Histórico da Seleção", Box::new(ShowSelectionHistory))
            .menu("Comparar com Não Modificado", Box::new(CompareWithUnmodified));
        // Guides of the `.editorconfig` are changed there, not here.
        if !self.visuals_follow_options() {
            return menu;
        }
        let past_line_end =
            editor.context_menu_hit().is_some_and(|hit| match (hit.area, hit.row) {
                (InputHitArea::Text { offset, .. }, Some(row)) => {
                    offset == editor.text().line_end_offset(row)
                }
                _ => false,
            });
        let column = self
            .menu_position
            .zip(guides::column_zero(editor))
            .and_then(|(at, zero)| guides::column_at(zero, guides::char_width(window, cx), at.x));
        let Some(column) = column.filter(|_| past_line_end) else { return menu };
        let near = self.column_guides().iter().find(|guide| guide.abs_diff(column) <= 1);
        menu = menu.separator();
        match near {
            Some(&guide) => menu.menu("Remover guia", Box::new(ToggleColumnGuide(guide))),
            None => menu.menu(
                format!("Adicionar guia nesta coluna ({column})"),
                Box::new(ToggleColumnGuide(column)),
            ),
        }
    }
}
