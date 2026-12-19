//! "Find" panel: searches all files in the solution.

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
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use olaria_core::editing::search::{LineMatch, SearchQuery, SearchResults};

use crate::{
    assets::AppIcon,
    theme::{accents, editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindEvent {
    Search(SearchQuery),
    Open(PathBuf, (u32, u32)),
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

pub struct FindPanel {
    root: PathBuf,
    text: Entity<InputState>,
    include: Entity<InputState>,
    match_case: bool,
    whole_word: bool,
    regex: bool,
    status: Status,
    rows: Rc<Vec<Row>>,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<FindEvent> for FindPanel {}
impl EventEmitter<PanelEvent> for FindPanel {}

impl FindPanel {
    pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| InputState::new(window, cx).placeholder("Localizar em arquivos"));
        let include = cx.new(|cx| InputState::new(window, cx).placeholder("Tipos, como *.cs"));
        let on_input = |this: &mut Self, _, event: &InputEvent, cx: &mut Context<Self>| {
            if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                this.search(cx);
            }
        };
        let subscriptions = [cx.subscribe(&text, on_input), cx.subscribe(&include, on_input)];
        Self {
            root,
            text,
            include,
            match_case: false,
            whole_word: false,
            regex: false,
            status: Status::Idle,
            rows: Rc::default(),
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Moves focus to the field. Text selected in the editor becomes the search.
    pub fn start(&mut self, selected: SharedString, window: &mut Window, cx: &mut Context<Self>) {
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
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        self.status = Status::Searching;
        cx.emit(FindEvent::Search(SearchQuery {
            text: self.text.read(cx).value().into(),
            match_case: self.match_case,
            whole_word: self.whole_word,
            regex: self.regex,
            include: self.include.read(cx).value().into(),
            ..SearchQuery::default()
        }));
        cx.notify();
    }

    /// Shows places in the code that did not come from a text search, like references.
    pub fn show_locations(&mut self, title: &str, results: SearchResults, cx: &mut Context<Self>) {
        let status = format!("{title}: {}", summary(&results));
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
                this.search(cx);
            }),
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
    match results.truncated {
        true => format!("Primeiros {lines} em {files}. Refine a busca para ver o resto.").into(),
        false => format!("{lines} em {files}").into(),
    }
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
        let muted = cx.theme().muted_foreground;
        let status = match &self.status {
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
        };
        let list = uniform_list(
            "find-results",
            self.rows.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.map(|index| this.render_row(index, cx)).collect::<Vec<_>>()
            }),
        );
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(
                h_flex()
                    .flex_none()
                    .p_2()
                    .gap_2()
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
                    .child(
                        div().w(ui(180.)).child(
                            Input::new(&self.include)
                                .id("find-include")
                                .small()
                                .aria_label("Tipos de arquivo"),
                        ),
                    )
                    .children(status),
            )
            .when(!self.rows.is_empty(), |panel| panel.child(list.flex_1()))
    }
}
