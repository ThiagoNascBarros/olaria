//! Painel "Resposta HTTP" e a margem dos arquivos `.http`.

use std::ops::Range;

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window,
    assets::IconNamed as _,
    component::{
        ActiveTheme as _, Sizable as _, StyledExt as _,
        button::Toggle,
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Editor, EditorState, LineDecoration, LineDecorationProvider},
        spinner::Spinner,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::http::{HttpFile, Response, format_json};

use super::tests::duration_label;
use crate::{assets::AppIcon, theme::editor_background};

enum State {
    Empty,
    Sending(SharedString),
    Failed(SharedString),
    Done(Response),
}

pub struct ResponsePanel {
    state: State,
    shows_headers: bool,
    body: Entity<EditorState>,
    headers: Entity<EditorState>,
    focus_handle: FocusHandle,
}

impl EventEmitter<PanelEvent> for ResponsePanel {}

impl ResponsePanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut editor =
            |language: &'static str| cx.new(|cx| EditorState::new(window, cx).language(language));
        let (body, headers) = (editor("json"), editor("text"));
        Self {
            state: State::Empty,
            shows_headers: false,
            body,
            headers,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn response(&self) -> Option<&Response> {
        match &self.state {
            State::Done(response) => Some(response),
            _ => None,
        }
    }

    pub fn start(&mut self, what: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.state = State::Sending(what.into());
        cx.notify();
    }

    pub fn finish(
        &mut self,
        result: Result<Response, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state = match result {
            Ok(response) => {
                let text = match response.is_json() {
                    true => format_json(&response.body),
                    false => response.body.clone(),
                };
                self.body.update(cx, |body, cx| body.set_value(text, window, cx));
                let headers = response.headers.clone();
                self.headers.update(cx, |editor, cx| editor.set_value(headers, window, cx));
                State::Done(response)
            }
            Err(error) => State::Failed(error.into()),
        };
        cx.notify();
    }

    fn render_response(
        &self,
        response: &Response,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let color = match response.code {
            200..300 => theme.success,
            300..400 => theme.info,
            400..500 => theme.warning,
            _ => theme.danger,
        };
        let muted = theme.muted_foreground;
        let border = theme.border;
        let shown = if self.shows_headers { &self.headers } else { &self.body };
        let choose = |headers: bool| {
            cx.listener(move |this: &mut Self, _: &bool, _, cx| {
                this.shows_headers = headers;
                cx.notify();
            })
        };
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .px_3()
                    .py_1p5()
                    .gap_3()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        Toggle::new("response-body")
                            .small()
                            .label("Corpo")
                            .checked(!self.shows_headers)
                            .on_click(choose(false)),
                    )
                    .child(
                        Toggle::new("response-headers")
                            .small()
                            .label("Cabeçalhos")
                            .checked(self.shows_headers)
                            .on_click(choose(true)),
                    )
                    .child(div().flex_1())
                    .child(div().font_semibold().text_color(color).child(response.status.clone()))
                    .child(div().text_color(muted).child(duration_label(response.duration)))
                    .child(div().text_color(muted).child(size_label(response.size))),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(Editor::new(shown).h_full().readonly(true).bordered(false)),
            )
    }
}

fn size_label(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.).replace('.', ","),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.).replace('.', ","),
    }
}

impl BasePanel for ResponsePanel {
    fn panel_name(&self) -> &'static str {
        "http-response"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for ResponsePanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Resposta HTTP"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for ResponsePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ResponsePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let message = |text: SharedString| div().p_3().child(text);
        div().size_full().bg(editor_background(cx)).track_focus(&self.focus_handle).map(|panel| {
            match &self.state {
                State::Empty => panel.child(
                    message(
                        "Abra um arquivo .http e clique no botão ao lado da requisição.".into(),
                    )
                    .text_color(cx.theme().muted_foreground),
                ),
                State::Sending(what) => panel.child(
                    h_flex().p_3().gap_2().child(Spinner::new().small()).child(what.clone()),
                ),
                State::Failed(error) => {
                    panel.child(message(error.clone()).text_color(cx.theme().danger))
                }
                State::Done(response) => panel.child(self.render_response(response, cx)),
            }
        })
    }
}

/// Botão de enviar na margem, ao lado de cada requisição.
pub struct SendMarks(pub HttpFile);

impl LineDecorationProvider for SendMarks {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let requests = self.0.requests.iter().filter(|request| rows.contains(&request.line));
        let mark = |line| {
            LineDecoration::new(line).with_gutter_icon(AppIcon::Play.path(), cx.theme().success)
        };
        requests.map(|request| mark(request.line)).collect()
    }

    fn has_gutter_icons(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::size_label;

    #[test]
    fn sizes_use_the_closest_unit() {
        assert_eq!(size_label(27), "27 B");
        assert_eq!(size_label(1536), "1,5 KB");
        assert_eq!(size_label(5 * 1_048_576), "5,0 MB");
    }
}
