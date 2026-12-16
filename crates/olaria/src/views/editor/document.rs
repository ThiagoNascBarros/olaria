//! Uma aba do editor.

use std::{ffi::OsStr, ops::Range, path::PathBuf, rc::Rc};

use gpui_kit::{
    App, AppContext as _, Context, DispatchPhase, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, ParentElement as _, Render,
    ScrollEvent, SharedString, Styled as _, Subscription, Window, canvas,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{
            Editor, EditorState, GutterColumn, InputEvent, InputHitArea, LineDecorationCollection,
            RopeExt as _, TabSize,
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
    editing::{
        document::Document,
        editorconfig::EditorStyle,
        edits::{self, PositionEdit},
    },
    http,
};

use super::response::SendMarks;
use crate::{
    assets::AppIcon,
    integrations::language::{FileEdits, OpenTexts},
    theme::{code_size, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentEvent {
    /// A aba passou a ser a que recebe os comandos.
    Activated,
    CloseRequested,
    Edited,
    /// Mostrar outro lugar do código, como a definição de um símbolo.
    Open(PathBuf, (u32, u32)),
    /// Trocas, talvez em vários arquivos, pedidas por uma refatoração.
    ApplyEdits(FileEdits, OpenTexts),
    /// Clique na margem, ao lado desta linha, a partir de 0.
    GutterClicked(usize),
    /// Como resolver o que impediu o salvamento automático.
    Resolve(ConflictChoice),
    /// Aumentar ou diminuir o código com a roda do mouse.
    Zoom(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    Compare,
    UseDisk,
    KeepMine,
}

/// Por que o salvamento automático parou nesta aba.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveProblem {
    ChangedOnDisk,
    Failed(SharedString),
}

pub struct DocumentPanel {
    document: Document,
    editor: Entity<EditorState>,
    /// Texto que está no disco, para saber se há alteração a salvar.
    saved: SharedString,
    dirty: bool,
    problem: Option<SaveProblem>,
    saved_at: Option<Zoned>,
    /// Botões de enviar na margem de um arquivo `.http`.
    send_marks: Option<LineDecorationCollection>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<DocumentEvent> for DocumentPanel {}
impl EventEmitter<PanelEvent> for DocumentPanel {}

impl DocumentPanel {
    pub fn new(
        document: Document,
        text: String,
        style: EditorStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = SharedString::from(text);
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language_of(&document))
                .line_number(true)
                .soft_wrap(false)
                .tab_size(TabSize { tab_size: style.indent, hard_tabs: style.use_tabs })
                .default_value(saved.clone())
        });
        let subscriptions = [
            cx.subscribe(&editor, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    this.update_dirty(cx);
                    this.update_send_marks(cx);
                    cx.emit(DocumentEvent::Edited);
                }
                InputEvent::Focus => cx.emit(DocumentEvent::Activated),
                InputEvent::Blur | InputEvent::PressEnter { .. } => {}
            }),
            // Não há evento de cursor; o editor só avisa que algo mudou.
            cx.observe(&editor, |_, _, cx| cx.notify()),
        ];
        let mut this = Self {
            send_marks: None,
            document,
            editor,
            saved,
            dirty: false,
            problem: None,
            saved_at: None,
            _subscriptions: subscriptions,
        };
        this.update_send_marks(cx);
        this
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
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

    /// Hora da última gravação desde que a aba foi aberta.
    pub fn saved_at(&self) -> Option<&Zoned> {
        self.saved_at.as_ref()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn name(&self) -> SharedString {
        let path = self.document.path();
        path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned().into()
    }

    /// Troca o texto sem marcar como salvo. Serve para devolver o que estava em edição.
    pub fn restore_unsaved(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| editor.replace_all(text, window, cx));
        self.update_dirty(cx);
        cx.emit(DocumentEvent::Edited);
    }

    /// Aplica trocas dadas em bytes do texto atual, mantendo o cursor no mesmo lugar do código.
    pub fn apply_edits(
        &mut self,
        mut edits: Vec<(Range<usize>, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if edits.is_empty() {
            return;
        }
        // Do fim para o começo, para uma troca não deslocar as posições das seguintes.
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
        self.update_dirty(cx);
        cx.emit(DocumentEvent::Edited);
    }

    /// Trocas com posições do servidor de linguagem.
    pub fn apply_position_edits(
        &mut self,
        edits: &[PositionEdit],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edits = edits::to_byte_edits(&self.text(cx), edits);
        self.apply_edits(edits, window, cx);
    }

    pub fn set_diagnostics(&self, items: Vec<lsp_types::Diagnostic>, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            let text = editor.text().clone();
            if let Some(diagnostics) = editor.diagnostics_mut() {
                diagnostics.reset(&text);
                diagnostics.extend(items);
            }
            cx.notify();
        });
    }

    /// Aplica as regras do `.editorconfig` que valem na hora de salvar.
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

    /// Leva o cursor a uma linha e coluna, a partir de 0, e mostra o trecho.
    pub fn go_to(
        &mut self,
        (line, column): (u32, u32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = Position::new(line, column);
        self.editor.update(cx, |editor, cx| editor.set_cursor_position(position, window, cx));
    }

    pub fn word_at_cursor(&self, cx: &App) -> String {
        let editor = self.editor.read(cx);
        editor.text().word_at(editor.cursor())
    }

    /// Largura do recuo e se ele usa tabulações.
    pub fn indent(&self, cx: &App) -> (usize, bool) {
        let tab = self.editor.read(cx).indent_tab_size();
        (tab.tab_size, tab.hard_tabs)
    }

    /// Linha e coluna do cursor, a partir de 1.
    pub fn cursor(&self, cx: &App) -> (u32, u32) {
        let position = self.editor.read(cx).cursor_position();
        (position.line + 1, position.character + 1)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| editor.focus(window, cx));
    }

    /// Registra que `text` foi gravado. O usuário pode ter digitado mais durante a gravação.
    pub fn mark_saved(&mut self, document: Document, text: SharedString, cx: &mut Context<Self>) {
        self.saved_at = Some(Zoned::now());
        self.set_saved(document, text, cx);
    }

    fn set_saved(&mut self, document: Document, text: SharedString, cx: &mut Context<Self>) {
        self.document = document;
        self.saved = text;
        self.problem = None;
        self.update_dirty(cx);
    }

    /// Descarta o texto em edição e mostra o que está no disco.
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

    fn update_dirty(&mut self, cx: &mut Context<Self>) {
        let rope = self.editor.read(cx).text();
        self.dirty = rope.len() != self.saved.len() || *rope != *self.saved;
        if !self.dirty {
            // Não sobrou nada para salvar.
            self.problem = None;
        }
        cx.notify();
    }
}

fn language_of(document: &Document) -> &'static str {
    match document.path().extension().and_then(OsStr::to_str) {
        Some("cs" | "csx") => "csharp",
        Some("json") => "json",
        // shortcut: sem cores para o C# dentro das páginas; isso pediria uma gramática de Razor.
        Some("razor" | "cshtml" | "html" | "htm") => "html",
        // O XML é parecido o bastante para as cores do HTML servirem.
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

    /// O dock fecha sem perguntar. Aqui quem fecha é o botão do título, que passa pela confirmação.
    fn closable(&self, _: &App) -> bool {
        false
    }

    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        if active {
            cx.emit(DocumentEvent::Activated);
        }
    }
}

impl Panel for DocumentPanel {
    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.name();
        h_flex()
            .gap_1p5()
            .child(name.clone())
            .when(self.dirty, |title| {
                title.child(div().size(ui(7.)).rounded_full().bg(cx.theme().primary))
            })
            .child(
                // Sem isto, o clique no botão também seleciona ou arrasta a aba.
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.clone();
        let this = cx.entity();
        v_flex()
            .size_full()
            .children(self.problem.clone().map(|problem| self.render_problem(&problem, cx)))
            .capture_any_mouse_down(cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                let hit = editor.read(cx).hit_test(event.position);
                if let Some(hit) = hit
                    && event.button == MouseButton::Left
                    && let InputHitArea::Gutter { column, .. } = hit.area
                    // A coluna de dobrar código tem o clique dela.
                    && column != Some(GutterColumn::FoldIcons)
                    && let Some(row) = hit.row
                {
                    cx.stop_propagation();
                    cx.emit(DocumentEvent::GutterClicked(row));
                }
            }))
            .child(
                // Antes do editor, que de outro modo rolaria o texto junto com o zoom.
                canvas(
                    |bounds, _, _| bounds,
                    move |_, bounds, window, _| {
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
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(
                div().flex_1().min_h_0().child(
                    // Sem isto, o editor usaria a borda dos campos, forte demais para um painel.
                    Editor::new(&self.editor)
                        .h_full()
                        .text_size(code_size(cx))
                        .border_color(cx.theme().border),
                ),
            )
    }
}
