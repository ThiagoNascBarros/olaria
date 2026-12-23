//! What an operation with a Git server is doing, and what it asks (OLARIA-061): the user and the
//! password, the passphrase of a key or whether to trust a server. It shows where the operation
//! was started from, the Git panel or the start screen, and takes no space otherwise.

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        progress::Progress as ProgressBar,
        v_flex,
    },
    div,
};
use olaria_core::vcs::git::{Progress, Question};

use crate::assets::AppIcon;

/// What was typed for a [`Question`].
#[derive(Clone, PartialEq, Eq)]
pub struct Answer {
    pub username: String,
    pub secret: String,
    /// "Lembrar" is on.
    pub remember: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub enum ConnectionEvent {
    Cancel,
    Answer(Answer),
    /// The server is who it says it is.
    Trust,
}

struct Asked {
    question: Question,
    /// Whether Git has where to keep the password.
    can_remember: bool,
}

pub struct ConnectionView {
    /// What is being done; `None` when nothing is.
    title: Option<SharedString>,
    progress: Option<Progress>,
    asked: Option<Asked>,
    username: Entity<InputState>,
    secret: Entity<InputState>,
    remember: bool,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<ConnectionEvent> for ConnectionView {}

/// The server of an address, without what comes before and after it.
fn server(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest)
}

impl ConnectionView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let username = cx.new(|cx| InputState::new(window, cx));
        let secret = cx.new(|cx| InputState::new(window, cx).masked(true));
        let subscriptions =
            [
                cx.subscribe_in(&username, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { .. } => {
                            this.secret.update(cx, |secret, cx| secret.focus(window, cx));
                        }
                        _ => cx.notify(),
                    }
                }),
                cx.subscribe_in(&secret, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { .. } => this.submit(window, cx),
                        _ => cx.notify(),
                    }
                }),
            ];
        Self {
            title: None,
            progress: None,
            asked: None,
            username,
            secret,
            remember: true,
            _subscriptions: subscriptions,
        }
    }

    pub fn is_active(&self) -> bool {
        self.title.is_some()
    }

    pub fn question(&self) -> Option<&Question> {
        self.asked.as_ref().map(|asked| &asked.question)
    }

    pub fn progress(&self) -> Option<&Progress> {
        self.progress.as_ref()
    }

    pub fn start(&mut self, title: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.title = Some(title.into());
        self.progress = None;
        self.asked = None;
        cx.notify();
    }

    pub fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.title = None;
        self.progress = None;
        self.close_question(window, cx);
    }

    pub fn set_progress(&mut self, progress: Progress, cx: &mut Context<Self>) {
        if self.is_active() && self.progress.as_ref() != Some(&progress) {
            self.progress = Some(progress);
            cx.notify();
        }
    }

    pub fn ask(
        &mut self,
        question: Question,
        can_remember: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let username = match &question {
            Question::Password { username, .. } => username.clone().unwrap_or_default(),
            _ => String::new(),
        };
        let asks_username = matches!(question, Question::Username { .. });
        self.username.update(cx, |input, cx| {
            input.set_value(username, window, cx);
            if asks_username {
                input.focus(window, cx);
            }
        });
        if !asks_username && !matches!(question, Question::Trust { .. }) {
            self.secret.update(cx, |input, cx| input.focus(window, cx));
        }
        self.asked = Some(Asked { question, can_remember });
        cx.notify();
    }

    fn close_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asked = None;
        // The password does not stay in the field.
        self.secret.update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn can_submit(&self, cx: &Context<Self>) -> bool {
        let is_filled = |input: &Entity<InputState>| !input.read(cx).value().is_empty();
        match self.question() {
            Some(Question::Username { .. }) => is_filled(&self.username),
            Some(Question::Trust { .. }) | None => false,
            Some(_) => is_filled(&self.secret),
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_submit(cx) {
            return;
        }
        let answer = Answer {
            username: self.username.read(cx).value().trim().to_owned(),
            secret: self.secret.read(cx).value().to_string(),
            remember: self.remember,
        };
        self.close_question(window, cx);
        cx.emit(ConnectionEvent::Answer(answer));
    }

    fn render_progress(&self, title: SharedString, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let progress = self.progress.as_ref();
        let percent = progress.and_then(|it| it.percent);
        let stage = match (progress, percent) {
            (Some(progress), Some(percent)) => format!("{}: {percent}%", progress.stage),
            (Some(progress), None) => format!("{}...", progress.stage),
            (None, _) => title.to_string(),
        };
        let bar = ProgressBar::new("connection-progress").w_full().accessibility_label(title);
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .id("connection-stage")
                            .aria_label(stage.clone())
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(stage)
                            .test_support(),
                    )
                    .children(progress.map(|it| {
                        div().flex_none().text_xs().text_color(muted).child(it.detail.clone())
                    }))
                    .child(
                        Button::new("connection-cancel")
                            .outline()
                            .xsmall()
                            .label("Cancelar")
                            .accessibility_label("Cancelar operação do Git")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ConnectionEvent::Cancel))),
                    ),
            )
            .child(match percent {
                Some(percent) => bar.value(f32::from(percent)),
                None => bar.loading(true),
            })
            .into_any_element()
    }

    fn render_question(&self, asked: &Asked, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let (icon, title, note) = match &asked.question {
            Question::Username { url } | Question::Password { url, .. } => {
                (AppIcon::PersonKey, format!("{} pede acesso", server(url)), None)
            }
            Question::Passphrase { key } => {
                (AppIcon::PersonKey, "A chave SSH tem uma frase secreta".into(), Some(key.clone()))
            }
            Question::Trust { host, fingerprint } => (
                AppIcon::ShieldQuestion,
                format!("Primeira conexão com {host}"),
                Some(format!(
                    "Confira se a impressão digital é a que o servidor divulga:\n{fingerprint}"
                )),
            ),
            Question::Other(text) => (AppIcon::PersonKey, text.clone(), None),
        };
        let title = SharedString::from(title);
        let card = v_flex()
            .p_3()
            .gap_2()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .child(
                h_flex()
                    .gap_2()
                    .child(Icon::new(icon).small().flex_none().text_color(cx.theme().primary))
                    .child(
                        div()
                            .id("connection-question")
                            .aria_label(title.clone())
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title)
                            .test_support(),
                    ),
            )
            .children(note.map(|note| {
                div().text_xs().text_color(muted).children(
                    note.lines().map(|line| div().child(line.to_owned())).collect::<Vec<_>>(),
                )
            }));
        let cancel = Button::new("refuse")
            .ghost()
            .small()
            .label("Cancelar")
            .accessibility_label("Não responder ao servidor")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ConnectionEvent::Cancel)));
        if matches!(asked.question, Question::Trust { .. }) {
            let trust = Button::new("trust").primary().small().label("Confiar").on_click(
                cx.listener(|this, _, window, cx| {
                    this.close_question(window, cx);
                    cx.emit(ConnectionEvent::Trust);
                }),
            );
            return card.child(h_flex().gap_2().child(trust).child(cancel)).into_any_element();
        }
        let is_login =
            matches!(asked.question, Question::Username { .. } | Question::Password { .. });
        let secret_label = match asked.question {
            Question::Passphrase { .. } => "Frase secreta",
            Question::Other(_) => "Resposta",
            _ => "Senha ou token",
        };
        let field = |label: &'static str, input: Input| {
            v_flex().gap_1().child(div().text_xs().text_color(muted).child(label)).child(input)
        };
        let is_http = matches!(&asked.question, Question::Username { url } | Question::Password { url, .. } if url.starts_with("http"));
        let remember = match (is_http, asked.can_remember) {
            (false, _) => None,
            (true, true) => Some(
                Checkbox::new("remember")
                    .label("Lembrar")
                    .checked(self.remember)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.remember = *checked;
                        cx.notify();
                    }))
                    .into_any_element(),
            ),
            (true, false) => Some(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(
                        "Vale só para esta vez: o Git não tem um auxiliar de credenciais. Veja \
                         como configurar em Git › Configurações do Git.",
                    )
                    .into_any_element(),
            ),
        };
        card.children(is_login.then(|| {
            let can_change = matches!(asked.question, Question::Username { .. });
            let input = Input::new(&self.username).id("git-username").small();
            field("Usuário", input.aria_label("Usuário do servidor").disabled(!can_change))
        }))
        .child(field(
            secret_label,
            Input::new(&self.secret)
                .id("git-secret")
                .small()
                .aria_label("Senha do servidor")
                .mask_toggle(),
        ))
        .children(remember)
        .child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("answer")
                        .primary()
                        .small()
                        .label("Continuar")
                        .disabled(!self.can_submit(cx))
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                )
                .child(cancel),
        )
        .into_any_element()
    }
}

impl Render for ConnectionView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(title) = self.title.clone() else { return div() };
        let content = match &self.asked {
            Some(asked) => self.render_question(asked, cx),
            None => self.render_progress(title, cx),
        };
        v_flex().w_full().child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::server;

    #[test]
    fn the_server_is_what_the_user_recognizes() {
        assert_eq!(server("https://github.com"), "github.com");
        assert_eq!(server("https://git.empresa.com:8443/loja.git"), "git.empresa.com:8443");
        assert_eq!(server("ssh://servidor"), "servidor");
    }
}
