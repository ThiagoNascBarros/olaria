//! Visualizers (OLARIA-049): a text or a collection of the debugged program in a tab.

use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _, Toggle},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Editor, EditorState, Input, InputEvent, InputState},
        v_flex,
    },
    div, uniform_list,
};
use olaria_core::debug::visualize::{MAX_ROWS, Table, TextView};

use crate::{
    assets::AppIcon,
    integrations::debugger::Visual,
    theme::{code_size, editor_background, ui},
};

/// "Exportar CSV": the name suggested and the contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportCsv(pub String, pub String);

enum Contents {
    Text {
        original: String,
        view: TextView,
        editor: Entity<EditorState>,
        /// Why the text cannot be shown this way.
        problem: Option<SharedString>,
    },
    Table {
        table: Table,
        more: bool,
        filter: Entity<InputState>,
        /// The rows that match the filter.
        shown: Vec<usize>,
        _subscription: Subscription,
    },
}

pub struct VisualizerPanel {
    title: SharedString,
    contents: Contents,
    focus_handle: FocusHandle,
}

impl EventEmitter<PanelEvent> for VisualizerPanel {}
impl EventEmitter<ExportCsv> for VisualizerPanel {}

impl VisualizerPanel {
    pub fn new(
        title: SharedString,
        visual: Visual,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let contents = Self::contents(visual, window, cx);
        Self { title, contents, focus_handle: cx.focus_handle() }
    }

    /// The same expression, opened again.
    pub fn show(&mut self, visual: Visual, window: &mut Window, cx: &mut Context<Self>) {
        self.contents = Self::contents(visual, window, cx);
        cx.notify();
    }

    pub fn expression(&self) -> &SharedString {
        &self.title
    }

    fn contents(visual: Visual, window: &mut Window, cx: &mut Context<Self>) -> Contents {
        match visual {
            Visual::Text(original) => {
                let view = TextView::guess(&original);
                let (editor, problem) = text_editor(&original, view, window, cx);
                Contents::Text { original, view, editor, problem }
            }
            Visual::Table(table, more) => {
                let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filtrar"));
                let subscription = cx.subscribe(&filter, |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Contents::Table { table, shown, .. } = &mut this.contents
                    {
                        *shown = table.filter(&input.read(cx).value());
                        cx.notify();
                    }
                });
                let shown = (0..table.rows.len()).collect();
                Contents::Table { table, more, filter, shown, _subscription: subscription }
            }
        }
    }

    fn choose(&mut self, chosen: TextView, window: &mut Window, cx: &mut Context<Self>) {
        if let Contents::Text { original, view, editor, problem } = &mut self.contents {
            *view = chosen;
            (*editor, *problem) = text_editor(original, chosen, window, cx);
            cx.notify();
        }
    }

    /// The text shown, or the table as CSV, for the tests.
    pub fn text(&self, cx: &App) -> String {
        match &self.contents {
            Contents::Text { editor, .. } => editor.read(cx).text().to_string(),
            Contents::Table { table, .. } => table.to_csv(),
        }
    }

    fn render_text(
        &self,
        view: TextView,
        editor: &Entity<EditorState>,
        problem: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let choices = TextView::ALL.map(|choice| {
            Toggle::new(choice.label())
                .small()
                .label(choice.label())
                .checked(choice == view)
                .on_click(cx.listener(move |this, _: &bool, window, cx| {
                    this.choose(choice, window, cx);
                }))
        });
        let copied = editor.clone();
        v_flex()
            .size_full()
            .child(
                toolbar(cx)
                    .children(choices)
                    .child(div().flex_1())
                    .children(
                        problem.map(|problem| div().text_color(cx.theme().warning).child(problem)),
                    )
                    .child(
                        Button::new("copy-text")
                            .ghost()
                            .small()
                            .icon(Icon::new(AppIcon::Copy))
                            .label("Copiar")
                            .on_click(move |_, _, cx| {
                                let text = copied.read(cx).text().to_string();
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            }),
                    ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    Editor::new(editor)
                        .h_full()
                        .readonly(true)
                        .bordered(false)
                        .text_size(code_size(cx)),
                ),
            )
            .into_any_element()
    }

    fn render_table(
        &self,
        table: &Table,
        more: bool,
        filter: &Entity<InputState>,
        shown: &[usize],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = match shown.len() {
            1 => "1 item".to_owned(),
            count => format!("{count} itens"),
        };
        let notice = more.then(|| format!("Só os primeiros {MAX_ROWS} itens foram lidos."));
        let suggested = format!("{}.csv", self.title.replace(['/', '.', '[', ']', '"'], "-"));
        let border = cx.theme().border;
        let mono = cx.theme().mono_font_family.clone();
        let line = move || h_flex().w_full().flex_none().h(ui(24.)).px_2().gap_2().border_b_1();
        let number = || div().w(ui(48.)).flex_none();
        let cell = || div().flex_1().min_w(ui(60.)).truncate();
        let rows: Vec<_> =
            shown.iter().filter_map(|at| Some((*at, table.rows.get(*at)?.clone()))).collect();
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .child(
                toolbar(cx)
                    .child(
                        div().w(ui(220.)).child(
                            Input::new(filter)
                                .id("visualizer-filter")
                                .small()
                                .aria_label("Filtrar os itens"),
                        ),
                    )
                    .child(div().text_color(muted).child(count))
                    .children(
                        notice.map(|notice| div().text_color(cx.theme().warning).child(notice)),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("export-csv")
                            .ghost()
                            .small()
                            .icon(Icon::new(AppIcon::Export))
                            .label("Exportar CSV")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Contents::Table { table, .. } = &this.contents {
                                    cx.emit(ExportCsv(suggested.clone(), table.to_csv()));
                                }
                            })),
                    ),
            )
            .child(
                line()
                    .border_color(border)
                    .font_semibold()
                    .child(number().child("#"))
                    .children(table.columns.iter().map(|name| cell().child(name.clone()))),
            )
            .child(
                uniform_list("visualizer-rows", rows.len(), move |range, _, _| {
                    let rows = rows.get(range).unwrap_or_default().iter();
                    rows.map(|(at, cells)| {
                        line()
                            .id(("item", *at))
                            .aria_label(format!("Item {at}: {}", cells.join(", ")))
                            .test_support()
                            .border_color(border.opacity(0.4))
                            .child(number().text_color(muted).child(at.to_string()))
                            .children(cells.iter().map(|text| {
                                cell().font_family(mono.clone()).child(text.replace('\n', " "))
                            }))
                    })
                    .collect()
                })
                .flex_1()
                .min_h_0(),
            )
            .into_any_element()
    }
}

fn toolbar(cx: &App) -> gpui_kit::Div {
    h_flex().flex_none().px_2().py_1().gap_2().border_b_1().border_color(cx.theme().border)
}

fn text_editor(
    original: &str,
    view: TextView,
    window: &mut Window,
    cx: &mut Context<VisualizerPanel>,
) -> (Entity<EditorState>, Option<SharedString>) {
    let (text, problem) = match view.format(original) {
        Ok(text) => (text, None),
        Err(problem) => (original.to_owned(), Some(problem.into())),
    };
    let language = match view {
        TextView::Plain => "text",
        TextView::Json => "json",
        // XML is similar enough for the HTML highlighting to work.
        TextView::Xml | TextView::Html => "html",
    };
    let editor = cx.new(|cx| EditorState::new(window, cx).language(language).default_value(text));
    (editor, problem)
}

impl BasePanel for VisualizerPanel {
    fn panel_name(&self) -> &'static str {
        "visualizer"
    }
}

impl Panel for VisualizerPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(format!("Visualizador: {}", self.title).into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        format!("Visualizador: {}", self.title)
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for VisualizerPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for VisualizerPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let contents = match &self.contents {
            Contents::Text { view, editor, problem, .. } => {
                self.render_text(*view, editor, problem.clone(), cx)
            }
            Contents::Table { table, more, filter, shown, .. } => {
                self.render_table(table, *more, filter, shown, cx)
            }
        };
        div()
            .id("visualizer")
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(contents)
    }
}
