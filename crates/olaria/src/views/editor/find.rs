//! "Find" panel: searches and replaces in many files, with a preview before replacing.

use std::{path::PathBuf, rc::Rc};

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    StyledText, Subscription, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _, Toggle},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use olaria_core::editing::{
    replace::ReplacePlan,
    search::{LineMatch, SearchQuery, SearchResults},
};

use super::{QuickScope, replace_preview::Preview};
use crate::{
    assets::AppIcon,
    theme::{accents, editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindEvent {
    Search(SearchQuery, QuickScope),
    Open(PathBuf, (u32, u32)),
    /// Plan the replacement, to show it before anything changes.
    Preview {
        query: SearchQuery,
        replacement: String,
        scope: QuickScope,
    },
    /// Replace what the user kept checked.
    Apply(ReplacePlan),
    /// Undo the last replacement in files.
    Undo,
}

#[derive(Clone)]
enum Row {
    File { path: PathBuf, label: SharedString, count: usize },
    Line { path: PathBuf, found: LineMatch },
}

#[derive(Default)]
enum Status {
    #[default]
    Idle,
    Searching,
    Done(SharedString),
    Failed(SharedString),
}

/// Scopes of the panel: the selection belongs to the quick bar.
const SCOPES: [QuickScope; 4] =
    [QuickScope::Document, QuickScope::OpenDocuments, QuickScope::Project, QuickScope::Solution];

pub struct FindPanel {
    pub(super) root: PathBuf,
    text: Entity<InputState>,
    replacement: Entity<InputState>,
    include: Entity<InputState>,
    match_case: bool,
    whole_word: bool,
    regex: bool,
    preserve_case: bool,
    replace_mode: bool,
    scope: QuickScope,
    status: Status,
    rows: Rc<Vec<Row>>,
    pub(super) preview: Option<Preview>,
    /// Files that changed after the preview.
    pub(super) changed: Vec<PathBuf>,
    /// The last replacement in files, which can be undone.
    undo: Option<SharedString>,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<FindEvent> for FindPanel {}
impl EventEmitter<PanelEvent> for FindPanel {}

impl FindPanel {
    pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| InputState::new(window, cx).placeholder("Localizar em arquivos"));
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder("Substituir por"));
        let include = cx
            .new(|cx| InputState::new(window, cx).placeholder("Tipos, como *.cs; !*.Designer.cs"));
        let on_input = |this: &mut Self, _, event: &InputEvent, cx: &mut Context<Self>| {
            if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                this.search(cx);
            }
        };
        let subscriptions = [
            cx.subscribe(&text, on_input),
            cx.subscribe(&include, on_input),
            cx.subscribe(&replacement, |this, _, event: &InputEvent, cx| match event {
                // The preview shows the old replacement: it would no longer be what gets applied.
                InputEvent::Change => this.clear_preview(cx),
                InputEvent::PressEnter { .. } => this.preview(cx),
                InputEvent::Focus | InputEvent::Blur => {}
            }),
        ];
        Self {
            root,
            text,
            replacement,
            include,
            match_case: false,
            whole_word: false,
            regex: false,
            preserve_case: false,
            replace_mode: false,
            scope: QuickScope::Solution,
            status: Status::Idle,
            rows: Rc::default(),
            preview: None,
            changed: Vec::new(),
            undo: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Moves focus to the field. Text selected in the editor becomes the search.
    pub fn start(&mut self, selected: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.start_in(false, selected, window, cx);
    }

    /// Like [`FindPanel::start`], with the "Replace" tab.
    pub fn start_replace(
        &mut self,
        selected: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_in(true, selected, window, cx);
    }

    fn start_in(
        &mut self,
        replace_mode: bool,
        selected: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_mode = replace_mode;
        let is_word = !selected.is_empty() && !selected.contains('\n');
        self.text.update(cx, |text, cx| {
            if is_word {
                text.set_value(selected, window, cx);
            }
            text.focus(window, cx);
        });
        if is_word {
            self.search(cx);
        }
        cx.notify();
    }

    /// Opens the preview of a replacement started elsewhere, like the quick bar.
    pub fn start_preview(
        &mut self,
        query: &SearchQuery,
        replacement: &str,
        scope: QuickScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_mode = true;
        (self.match_case, self.whole_word, self.regex, self.preserve_case) =
            (query.match_case, query.whole_word, query.regex, query.preserve_case);
        self.scope = scope;
        self.text.update(cx, |text, cx| text.set_value(query.text.clone(), window, cx));
        self.replacement.update(cx, |text, cx| text.set_value(replacement.to_owned(), window, cx));
        self.preview(cx);
    }

    pub fn query(&self, cx: &App) -> SearchQuery {
        SearchQuery {
            text: self.text.read(cx).value().into(),
            match_case: self.match_case,
            whole_word: self.whole_word,
            regex: self.regex,
            preserve_case: self.preserve_case,
            include: self.include.read(cx).value().into(),
            exclude: String::new(),
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        self.status = Status::Searching;
        self.clear_preview(cx);
        cx.emit(FindEvent::Search(self.query(cx), self.scope));
        cx.notify();
    }

    fn preview(&mut self, cx: &mut Context<Self>) {
        if self.text.read(cx).value().is_empty() {
            return;
        }
        self.status = Status::Searching;
        self.changed.clear();
        let replacement = self.replacement.read(cx).value().to_string();
        cx.emit(FindEvent::Preview { query: self.query(cx), replacement, scope: self.scope });
        cx.notify();
    }

    pub(super) fn redo_preview(&mut self, cx: &mut Context<Self>) {
        self.preview(cx);
    }

    fn clear_preview(&mut self, cx: &mut Context<Self>) {
        if self.preview.take().is_some() || !self.changed.is_empty() {
            self.changed.clear();
            self.status = Status::Idle;
            cx.notify();
        }
    }

    pub fn set_preview(&mut self, plan: Result<ReplacePlan, SharedString>, cx: &mut Context<Self>) {
        match plan {
            Ok(plan) => {
                let preview = Preview::new(plan);
                self.status = Status::Done(preview.summary().into());
                self.preview = Some(preview);
            }
            Err(message) => {
                self.preview = None;
                self.status = Status::Failed(message);
            }
        }
        cx.notify();
    }

    /// Files that changed after the preview, which applying did not touch.
    pub fn set_changed(&mut self, changed: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.changed = changed;
        cx.notify();
    }

    /// The replacement was applied. `undo` describes it while it can be undone.
    pub fn set_applied(
        &mut self,
        message: SharedString,
        undo: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.preview = None;
        self.changed.clear();
        self.status = Status::Done(message);
        self.undo = undo;
        cx.notify();
    }

    pub fn set_undo(&mut self, undo: Option<SharedString>, cx: &mut Context<Self>) {
        self.undo = undo;
        cx.notify();
    }

    pub fn set_message(&mut self, message: SharedString, cx: &mut Context<Self>) {
        self.status = Status::Done(message);
        cx.notify();
    }

    /// What the status line says, after a search or a replacement.
    pub fn message(&self) -> Option<&SharedString> {
        match &self.status {
            Status::Done(text) | Status::Failed(text) => Some(text),
            Status::Idle | Status::Searching => None,
        }
    }

    pub fn preview_plan(&self) -> Option<&ReplacePlan> {
        self.preview.as_ref().map(Preview::plan)
    }

    pub(super) fn update_preview(
        &mut self,
        change: impl FnOnce(&mut Preview),
        cx: &mut Context<Self>,
    ) {
        if let Some(preview) = &mut self.preview {
            change(preview);
            self.status = Status::Done(preview.summary().into());
            cx.notify();
        }
    }

    pub(super) fn apply(&mut self, cx: &mut Context<Self>) {
        if let Some(preview) = &self.preview {
            let plan = preview.to_apply();
            if !plan.files.is_empty() {
                self.status = Status::Searching;
                cx.emit(FindEvent::Apply(plan));
                cx.notify();
            }
        }
    }

    /// Shows places in the code that did not come from a text search, like references.
    pub fn show_locations(&mut self, title: &str, results: SearchResults, cx: &mut Context<Self>) {
        let status = format!("{title}: {}", summary(&results));
        self.replace_mode = false;
        self.rows = Rc::new(self.to_rows(results));
        self.status = Status::Done(status.into());
        cx.notify();
    }

    fn to_rows(&self, results: SearchResults) -> Vec<Row> {
        let mut rows = Vec::new();
        for file in results.files {
            let label = file.path.strip_prefix(&self.root).unwrap_or(&file.path);
            rows.push(Row::File {
                label: label.display().to_string().into(),
                count: file.lines.len(),
                path: file.path.clone(),
            });
            let path = file.path;
            rows.extend(
                file.lines.into_iter().map(|found| Row::Line { path: path.clone(), found }),
            );
        }
        rows
    }

    pub fn set_results(
        &mut self,
        results: Result<SearchResults, SharedString>,
        cx: &mut Context<Self>,
    ) {
        let mut rows = Vec::new();
        self.status = match results {
            Err(message) => Status::Failed(message),
            Ok(_) if self.text.read(cx).value().is_empty() => Status::Idle,
            Ok(results) => {
                let status = summary(&results);
                rows = self.to_rows(results);
                Status::Done(status)
            }
        };
        self.rows = Rc::new(rows);
        cx.notify();
    }

    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        match self.rows.get(index) {
            Some(Row::File { path, .. }) => cx.emit(FindEvent::Open(path.clone(), (0, 0))),
            Some(Row::Line { path, found }) => {
                cx.emit(FindEvent::Open(path.clone(), (found.line, found.column)));
            }
            None => {}
        }
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let row = Button::new(("find-row", index))
            .ghost()
            .w_full()
            .h(ui(24.))
            .px_3()
            .rounded(px(0.))
            .justify_start()
            .on_click(cx.listener(move |this, _, _, cx| this.open(index, cx)));
        let muted = cx.theme().muted_foreground;
        match &self.rows[index] {
            Row::File { label, count, .. } => row.accessibility_label(label.clone()).child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(Icon::new(AppIcon::DocumentText).small().text_color(accents(cx).teal))
                    .child(div().font_semibold().child(label.clone()))
                    .child(div().text_xs().text_color(muted).child(count.to_string())),
            ),
            Row::Line { found, .. } => {
                let style = HighlightStyle {
                    color: Some(cx.theme().primary_foreground),
                    background_color: Some(cx.theme().primary),
                    ..Default::default()
                };
                let text = StyledText::new(found.text.clone())
                    .with_highlights([(found.highlight.clone(), style)]);
                row.accessibility_label(format!("Linha {}: {}", found.line + 1, found.text)).child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_xs()
                        .child(
                            div()
                                .flex_none()
                                .w(ui(56.))
                                .text_right()
                                .text_color(muted)
                                .child((found.line + 1).to_string()),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(text)),
                )
            }
        }
    }

    fn render_toggle(
        &self,
        id: &'static str,
        label: &'static str,
        tooltip: &'static str,
        checked: bool,
        set: fn(&mut Self, bool),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        Toggle::new(id).small().label(label).tooltip(tooltip).checked(checked).on_click(
            cx.listener(move |this, checked: &bool, _, cx| {
                set(this, *checked);
                match this.replace_mode && this.preview.is_some() {
                    true => this.preview(cx),
                    false => this.search(cx),
                }
            }),
        )
    }

    fn render_mode(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tab = |id: &'static str, label: &'static str, replace: bool| {
            let selected = self.replace_mode == replace;
            Button::new(id)
                .small()
                .label(label)
                .when(selected, |button| button.primary())
                .when(!selected, |button| button.ghost())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.replace_mode = replace;
                    this.text.update(cx, |text, cx| text.focus(window, cx));
                    cx.notify();
                }))
        };
        h_flex().gap_0p5().child(tab("find-mode-find", "Localizar", false)).child(tab(
            "find-mode-replace",
            "Substituir",
            true,
        ))
    }

    fn render_scope(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.scope;
        let this = cx.entity().downgrade();
        Button::new("find-scope")
            .small()
            .outline()
            .label(current.label())
            .accessibility_label(format!("Examinar: {}", current.label()))
            .tooltip("Examinar")
            .dropdown_menu(move |mut menu, _, _| {
                for scope in SCOPES {
                    let this = this.clone();
                    let item = PopupMenuItem::new(scope.label())
                        .checked(scope == current)
                        .on_click(move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                this.scope = scope;
                                this.search(cx);
                            })
                            .ok();
                        });
                    menu = menu.item(item);
                }
                menu
            })
    }

    fn render_status(&self, cx: &App) -> Option<gpui_kit::AnyElement> {
        let muted = cx.theme().muted_foreground;
        match &self.status {
            Status::Idle => None,
            Status::Searching => Some(Spinner::new().small().into_any_element()),
            Status::Done(text) => {
                Some(div().text_xs().text_color(muted).child(text.clone()).into_any_element())
            }
            Status::Failed(text) => Some(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(text.clone())
                    .into_any_element(),
            ),
        }
    }

    fn render_undo(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let undo = self.undo.clone()?;
        Some(
            Button::new("find-undo")
                .small()
                .ghost()
                .icon(Icon::new(AppIcon::Undo))
                .label("Desfazer substituição")
                .tooltip(undo)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(FindEvent::Undo))),
        )
    }
}

fn summary(results: &SearchResults) -> SharedString {
    let plural = |count: usize, one: &str, many: &str| match count {
        1 => format!("1 {one}"),
        _ => format!("{count} {many}"),
    };
    if results.matches == 0 {
        return "Nenhum resultado".into();
    }
    let lines = plural(results.matches, "resultado", "resultados");
    let files = plural(results.files.len(), "arquivo", "arquivos");
    let mut text = match results.truncated {
        true => format!("Primeiros {lines} em {files}. Refine a busca para ver o resto."),
        false => format!("{lines} em {files}"),
    };
    if results.skipped > 0 {
        text.push_str(&format!(
            " · {} (binário ou maior que 10 MB)",
            plural(results.skipped, "arquivo pulado", "arquivos pulados")
        ));
    }
    text.into()
}

impl BasePanel for FindPanel {
    fn panel_name(&self) -> &'static str {
        "find"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for FindPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Localizar"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for FindPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for FindPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.render_status(cx);
        let results = match (&self.preview, self.replace_mode) {
            (Some(_), true) => Some(self.render_preview(cx).into_any_element()),
            (None, false) if !self.rows.is_empty() => Some(
                uniform_list(
                    "find-results",
                    self.rows.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range.map(|index| this.render_row(index, cx)).collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .into_any_element(),
            ),
            _ => None,
        };
        let replace_row = self.replace_mode.then(|| {
            h_flex()
                .gap_2()
                .pl(ui(166.))
                .child(
                    div().w(ui(360.)).child(
                        Input::new(&self.replacement)
                            .id("find-replacement")
                            .small()
                            .aria_label("Substituir em arquivos")
                            .prefix(Icon::new(AppIcon::ReplaceAll).small()),
                    ),
                )
                .child(
                    Toggle::new("find-preserve")
                        .small()
                        .icon(Icon::new(AppIcon::PreserveCase))
                        .tooltip("Preservar maiúsculas")
                        .checked(self.preserve_case)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.preserve_case = *checked;
                            this.clear_preview(cx);
                        })),
                )
                .child(
                    Button::new("find-preview")
                        .small()
                        .outline()
                        .label("Visualizar substituição")
                        .on_click(cx.listener(|this, _, _, cx| this.preview(cx))),
                )
        });
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(
                v_flex()
                    .flex_none()
                    .p_2()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(self.render_mode(cx))
                            .child(
                                div().w(ui(360.)).child(
                                    Input::new(&self.text)
                                        .id("find-text")
                                        .small()
                                        .aria_label("Localizar em arquivos")
                                        .prefix(Icon::new(IconName::Search).small()),
                                ),
                            )
                            .child(self.render_toggle(
                                "find-case",
                                "Aa",
                                "Diferenciar maiúsculas",
                                self.match_case,
                                |this, value| this.match_case = value,
                                cx,
                            ))
                            .child(self.render_toggle(
                                "find-word",
                                "ab",
                                "Palavra inteira",
                                self.whole_word,
                                |this, value| this.whole_word = value,
                                cx,
                            ))
                            .child(self.render_toggle(
                                "find-regex",
                                ".*",
                                "Expressão regular",
                                self.regex,
                                |this, value| this.regex = value,
                                cx,
                            ))
                            .child(self.render_scope(cx))
                            .child(
                                div().w(ui(180.)).child(
                                    Input::new(&self.include)
                                        .id("find-include")
                                        .small()
                                        .aria_label("Tipos de arquivo"),
                                ),
                            )
                            .children(status)
                            .child(div().flex_1())
                            .children(self.render_undo(cx)),
                    )
                    .children(replace_row),
            )
            .children(self.render_changed(cx))
            .children(results)
    }
}
