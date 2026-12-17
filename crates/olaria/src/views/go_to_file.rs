//! "Ir para arquivo" (Go to file): finds a file by name, or a line with `name:line`.

use std::{path::PathBuf, rc::Rc};

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, Render, SharedString, Styled as _, Subscription,
    Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::support::fuzzy;

use crate::{
    assets::AppIcon,
    theme::{accents, ui},
};

const VISIBLE: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoToFileEvent {
    /// Open the file, or stay in the current one when only the line was typed.
    Go(Option<PathBuf>, Option<u32>),
    Dismiss,
}

#[derive(Clone)]
pub struct FileEntry {
    pub path: PathBuf,
    /// Path relative to the solution.
    pub label: SharedString,
}

pub struct GoToFile {
    files: Rc<Vec<FileEntry>>,
    shown: Vec<FileEntry>,
    selected: usize,
    query: Entity<InputState>,
    _subscription: Subscription,
}

impl EventEmitter<GoToFileEvent> for GoToFile {}

impl GoToFile {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Nome do arquivo, ou :linha no arquivo atual")
        });
        query.update(cx, |query, cx| query.focus(window, cx));
        let subscription = cx.subscribe(&query, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => this.filter(cx),
            InputEvent::PressEnter { .. } => this.confirm(this.selected, cx),
            InputEvent::Focus | InputEvent::Blur => {}
        });
        Self {
            files: Rc::default(),
            shown: Vec::new(),
            selected: 0,
            query,
            _subscription: subscription,
        }
    }

    pub fn set_files(&mut self, files: Vec<FileEntry>, cx: &mut Context<Self>) {
        self.files = Rc::new(files);
        self.filter(cx);
    }

    /// Splits `name:12` into name and line.
    fn parse(text: &str) -> (&str, Option<u32>) {
        match text.trim().rsplit_once(':') {
            Some((name, "")) => (name, None),
            Some((name, line)) => match line.parse::<u32>() {
                Ok(line) => (name, Some(line.max(1))),
                Err(_) => (text.trim(), None),
            },
            None => (text.trim(), None),
        }
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value();
        let (name, _) = Self::parse(&text);
        self.shown = if name.is_empty() {
            self.files.iter().take(VISIBLE).cloned().collect()
        } else {
            fuzzy::rank(name, &self.files, |file| &file.label, VISIBLE)
                .into_iter()
                .cloned()
                .collect()
        };
        self.selected = 0;
        cx.notify();
    }

    fn confirm(&mut self, index: usize, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value();
        let (name, line) = Self::parse(&text);
        if name.is_empty() && line.is_some() {
            cx.emit(GoToFileEvent::Go(None, line));
        } else if let Some(file) = self.shown.get(index) {
            cx.emit(GoToFileEvent::Go(Some(file.path.clone()), line));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let last = self.shown.len().saturating_sub(1);
        match event.keystroke.key.as_str() {
            "down" => self.selected = if self.selected >= last { 0 } else { self.selected + 1 },
            "up" => self.selected = self.selected.checked_sub(1).unwrap_or(last),
            "escape" => cx.emit(GoToFileEvent::Dismiss),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for GoToFile {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let teal = accents(cx).teal;
        let rows = self.shown.iter().enumerate().map(|(index, file)| {
            let (folder, name) = file.label.rsplit_once('/').unwrap_or(("", &file.label));
            Button::new(("file", index))
                .ghost()
                .w_full()
                .h(ui(34.))
                .px_4()
                .rounded(px(0.))
                .accessibility_label(file.label.clone())
                .when(index == self.selected, |row| row.bg(cx.theme().accent))
                .on_click(cx.listener(move |this, _, _, cx| this.confirm(index, cx)))
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .child(Icon::new(AppIcon::DocumentText).small().text_color(teal))
                        .child(div().flex_none().font_semibold().child(name.to_owned()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_right()
                                .text_color(cx.theme().muted_foreground)
                                .child(folder.to_owned()),
                        ),
                )
        });
        div()
            .id("go-to-file")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .pt(ui(96.))
            .bg(cx.theme().overlay)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(GoToFileEvent::Dismiss)),
            )
            .capture_key_down(cx.listener(Self::on_key))
            .child(
                v_flex()
                    .w(ui(640.))
                    .pb_2()
                    .bg(cx.theme().popover)
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius_lg)
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div().p_3().child(
                            Input::new(&self.query)
                                .id("go-to-file-query")
                                .aria_label("Ir para arquivo")
                                .prefix(Icon::new(IconName::Search).small()),
                        ),
                    )
                    .children(rows)
                    .when(self.shown.is_empty(), |list| {
                        list.child(
                            div()
                                .px_4()
                                .py_2()
                                .text_color(cx.theme().muted_foreground)
                                .child("Nenhum arquivo corresponde."),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::GoToFile;

    #[test]
    fn line_number_is_split_from_the_name() {
        assert_eq!(GoToFile::parse("Program.cs:12"), ("Program.cs", Some(12)));
        assert_eq!(GoToFile::parse(":0"), ("", Some(1)));
        assert_eq!(GoToFile::parse("Program.cs:"), ("Program.cs", None));
        assert_eq!(GoToFile::parse(" a:b "), ("a:b", None));
    }
}
