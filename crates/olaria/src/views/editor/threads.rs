//! The window "Threads" (OLARIA-053).

use gpui_kit::{
    AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use crate::{
    assets::AppIcon,
    integrations::debugger::{Debugger, ThreadKey},
    theme::{accents, ui},
};

struct Row {
    key: ThreadKey,
    process: SharedString,
    kind: &'static str,
    name: SharedString,
    place: SharedString,
    is_flagged: bool,
}

impl Row {
    fn matches(&self, search: &str) -> bool {
        let search = search.trim().to_lowercase();
        let texts = [&self.process, &self.name, &self.place];
        search.is_empty()
            || self.key.1.to_string().contains(&search)
            || self.kind.to_lowercase().contains(&search)
            || texts.iter().any(|text| text.to_lowercase().contains(&search))
    }
}

pub struct ThreadList {
    debugger: Entity<Debugger>,
    search: Entity<InputState>,
    only_flagged: bool,
    _subscriptions: [Subscription; 2],
}

impl ThreadList {
    pub fn new(debugger: Entity<Debugger>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Buscar"));
        let subscriptions = [
            cx.observe(&debugger, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        Self { debugger, search, only_flagged: false, _subscriptions: subscriptions }
    }

    fn rows(&self, cx: &Context<Self>) -> Vec<Row> {
        let debugger = self.debugger.read(cx);
        let sessions = debugger.sessions().iter();
        let rows = sessions.flat_map(|session| {
            session.threads().iter().map(move |thread| {
                let key = (session.id, thread.id);
                Row {
                    key,
                    process: session.name.clone(),
                    kind: thread.kind.label(),
                    name: thread.name.clone().into(),
                    place: thread.place().into(),
                    is_flagged: debugger.is_flagged(key),
                }
            })
        });
        let search = self.search.read(cx).value();
        rows.filter(|row| (row.is_flagged || !self.only_flagged) && row.matches(&search)).collect()
    }

    fn render_row(
        &self,
        row: Row,
        is_current: bool,
        has_several: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let key = row.key;
        let number = SharedString::from(key.1.to_string());
        let flag = if row.is_flagged { AppIcon::FlagFilled } else { AppIcon::Flag };
        let color = match row.is_flagged {
            true => accents(cx).breakpoint,
            false => cx.theme().muted_foreground.opacity(0.5),
        };
        let label = if row.is_flagged { "Tirar a bandeira de" } else { "Sinalizar" };
        let hover = cx.theme().list_hover;
        line(
            has_several,
            [number.clone(), row.process, row.kind.into(), row.name.clone(), row.place.clone()],
        )
        .id(SharedString::from(format!("thread-{}-{}", key.0, key.1)))
        .aria_label(format!("Thread {number} {}: {}", row.name, row.place))
        .when(is_current, |row| row.bg(cx.theme().list_active))
        .hover(move |row| row.bg(hover))
        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
            if event.click_count() == 2 {
                this.debugger.update(cx, |debugger, cx| debugger.choose_thread(key, None, cx));
            }
        }))
        .child(
            h_flex()
                .absolute()
                .left(ui(6.))
                .child(
                    Button::new("flag")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(flag).text_color(color))
                        .tooltip(label)
                        .accessibility_label(format!("{label} {number}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.debugger.update(cx, |debugger, cx| {
                                debugger.toggle_flag(key, cx);
                            });
                        })),
                )
                .when(is_current, |marks| {
                    let color = accents(cx).current_line;
                    marks.child(Icon::new(AppIcon::CurrentLine).small().text_color(color))
                }),
        )
        .test_support()
    }
}

fn line(has_several: bool, [id, process, kind, name, place]: [SharedString; 5]) -> gpui_kit::Div {
    let cell =
        |width: f32, text: SharedString| div().w(ui(width)).flex_none().truncate().child(text);
    h_flex()
        .relative()
        .w_full()
        .flex_none()
        .h(ui(26.))
        .pl(ui(56.))
        .pr_2()
        .gap_2()
        .child(cell(70., id))
        .when(has_several, |row| row.child(cell(120., process)))
        .child(cell(90., kind))
        .child(cell(170., name))
        .child(div().flex_1().min_w_0().truncate().child(place))
}

impl Render for ThreadList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Only while the window shows: it is one request for each thread.
        let debugger = self.debugger.clone();
        cx.defer(move |cx| debugger.update(cx, |debugger, cx| debugger.load_all_stacks(cx)));
        let rows = self.rows(cx);
        let debugger = self.debugger.read(cx);
        let (current, has_several) = (debugger.current_thread(), debugger.sessions().len() > 1);
        let is_stopped = debugger.sessions().iter().any(|session| session.is_stopped());
        let empty = rows.is_empty().then_some(match (is_stopped, debugger.is_active()) {
            (true, _) => "Nenhuma thread com este filtro.",
            (_, true) => "O programa está em execução.",
            _ => "Inicie a depuração para ver as threads.",
        });
        let rows: Vec<_> = rows
            .into_iter()
            .map(|row| {
                let is_current = Some(row.key) == current;
                self.render_row(row, is_current, has_several, cx)
            })
            .collect();
        let (border, muted) = (cx.theme().border, cx.theme().muted_foreground);
        let titles = ["ID", "Processo", "Categoria", "Nome", "Local"].map(SharedString::from);
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div().w(ui(220.)).child(
                            Input::new(&self.search)
                                .id("thread-search")
                                .xsmall()
                                .aria_label("Buscar threads"),
                        ),
                    )
                    .child(
                        Button::new("only-flagged")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(AppIcon::Flag))
                            .label("Só sinalizadas")
                            .selected(self.only_flagged)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.only_flagged = !this.only_flagged;
                                cx.notify();
                            })),
                    ),
            )
            .child(line(has_several, titles).border_b_1().border_color(border).text_color(muted))
            .children(empty.map(|text| div().px_3().py_2().text_color(muted).child(text)))
            .child(v_flex().flex_1().min_h_0().overflow_y_scrollbar().children(rows))
    }
}
