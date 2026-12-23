//! Entering with an account of GitHub, and leaving.

use gpui_kit::{
    Hsla,
    component::input::{Input, InputEvent},
    prelude::FluentBuilder as _,
};
use olaria_core::hosting::github::Polled;

use super::*;
use crate::theme::ui;

impl PullsPanel {
    pub(super) fn token_field(window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let token = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Token de acesso pessoal").masked(true)
        });
        cx.subscribe_in(&token, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.enter(window, cx);
            }
        })
        .detach();
        token
    }

    /// Whether someone entered before.
    pub(super) fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.has_looked, true) || self.entering.is_some() {
            return;
        }
        let site = self.site.clone();
        // The system may ask for the password of the keyring.
        let looking = cx.background_spawn(async move { site.remembered() });
        self.entering = Some(cx.spawn_in(window, async move |this, cx| {
            let account = looking.await;
            this.update_in(cx, |this, window, cx| {
                this.entering = None;
                if account.is_some() {
                    this.account = account;
                    this.go(this.page, window, cx);
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.token.read(cx).value().to_string();
        if token.trim().is_empty() || (self.entering.is_some() && self.code.is_none()) {
            return;
        }
        let site = self.site.clone();
        let checking = cx.background_spawn(async move { site.enter(&token) });
        (self.problem, self.code) = (None, None);
        self.entering = Some(cx.spawn_in(window, async move |this, cx| {
            let entered = checking.await;
            this.update_in(cx, |this, window, cx| this.entered(entered, window, cx)).ok();
        }));
        cx.notify();
    }

    fn entered(
        &mut self,
        entered: Result<Account, GitHubError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.entering, self.code) = (None, None);
        cx.notify();
        let account = match entered {
            Ok(account) => account,
            Err(GitHubError::SignedOut) => {
                self.problem = Some("O GitHub não aceitou este token.".into());
                return;
            }
            Err(error) => {
                self.problem = Some(error.to_string().into());
                return;
            }
        };
        self.token.update(cx, |token, cx| token.set_value("", window, cx));
        self.account = Some(account.clone());
        self.go(self.page, window, cx);
        let site = self.site.clone();
        let keeping = cx.background_spawn(async move { site.remember(&account) });
        cx.spawn(async move |this, cx| {
            if let Err(error) = keeping.await {
                let text = format!("O acesso vale só até fechar a solução. {error}");
                this.update(cx, |this, cx| {
                    this.problem = Some(text.into());
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// Asks for a code and waits until it is typed in the browser.
    fn enter_in_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let site = self.site.clone();
        self.problem = None;
        self.entering = Some(cx.spawn_in(window, async move |this, cx| {
            let asked = site.clone();
            let asking = cx.background_spawn(async move { asked.start_device() });
            let code = match asking.await {
                Some(Ok(code)) => code,
                Some(Err(error)) => {
                    this.update_in(cx, |this, window, cx| this.entered(Err(error), window, cx))
                        .ok();
                    return;
                }
                None => return,
            };
            let shown = Some(code.clone());
            this.update(cx, |this, cx| {
                this.code = shown;
                cx.notify();
            })
            .ok();
            let mut wait = code.interval.max(1);
            let entered = loop {
                cx.background_executor().timer(Duration::from_secs(wait)).await;
                let (site, code) = (site.clone(), code.clone());
                let polling = cx.background_spawn(async move { site.poll_device(&code) });
                match polling.await {
                    Ok(Polled::Waiting(seconds)) => wait = wait.max(seconds),
                    Ok(Polled::Entered(account)) => break Ok(account),
                    // The connection may come back before the code expires, and then GitHub says so.
                    Err(GitHubError::Connection(_)) => {}
                    Err(error) => break Err(error),
                }
            };
            this.update_in(cx, |this, window, cx| this.entered(entered, window, cx)).ok();
        }));
        cx.notify();
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.account = None;
        self.pulls.clear();
        (self.open, self.new, self.working, self.problem) = (None, None, None, None);
        let site = self.site.clone();
        cx.background_spawn(async move { site.forget().ok() }).detach();
        cx.notify();
    }

    pub(super) fn render_account(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = v_flex().p_4().gap_3().max_w(ui(520.));
        let title = |text: &'static str| div().text_lg().font_semibold().child(text);
        let muted: Hsla = cx.theme().muted_foreground;
        if let Some(account) = &self.account {
            let who = format!("Você entrou como {}.", account.login);
            let leave = Button::new("leave-github")
                .outline()
                .small()
                .label("Sair")
                .accessibility_label("Sair do GitHub")
                .on_click(cx.listener(|this, _, _, cx| this.leave(cx)));
            let list =
                Button::new("see-pulls").primary().small().label("Ver as pull requests").on_click(
                    cx.listener(|this, _, window, cx| this.go(PullsPage::List, window, cx)),
                );
            let who = div().id("github-account").aria_label(who.clone()).child(who).test_support();
            let buttons = h_flex().gap_2().child(list).child(leave);
            return page.child(title("GitHub")).child(who).child(buttons).into_any_element();
        }
        let is_waiting = self.entering.is_some();
        let page = page.child(title("Entrar no GitHub"));
        let page = page.when_some(self.code.clone(), |page, code| {
            let label = format!("Código: {}", code.user_code);
            let (text, address) = (code.user_code.clone(), code.verification_uri.clone());
            page.child("Digite este código na página do GitHub:")
                .child(
                    div()
                        .id("device-code")
                        .aria_label(label)
                        .text_2xl()
                        .font_semibold()
                        .font_family(cx.theme().mono_font_family.clone())
                        .child(code.user_code)
                        .test_support(),
                )
                .child(
                    h_flex().child(
                        Button::new("copy-code")
                            .primary()
                            .small()
                            .label("Copiar e abrir o navegador")
                            .on_click(move |_, _, cx| {
                                let copied = gpui_kit::ClipboardItem::new_string(text.clone());
                                cx.write_to_clipboard(copied);
                                cx.open_url(&address);
                            }),
                    ),
                )
                .child(div().text_color(muted).child("Esperando a autorização..."))
        });
        let has_browser = self.site.client_id.is_some() && self.code.is_none();
        let page = page.when(has_browser, |page| {
            page.child(
                h_flex().child(
                    Button::new("enter-in-browser")
                        .primary()
                        .small()
                        .label("Entrar pelo navegador")
                        .loading(is_waiting)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.enter_in_browser(window, cx);
                        })),
                ),
            )
            .child(div().text_color(muted).child("ou com um token"))
        });
        let field = Input::new(&self.token).id("github-token").small();
        page.child(
            h_flex()
                .gap_2()
                .child(div().flex_1().child(field.aria_label("Token do GitHub")))
                .child(
                    Button::new("enter-github")
                        .map(|it| {
                            if self.site.client_id.is_some() { it.outline() } else { it.primary() }
                        })
                        .small()
                        .label("Entrar")
                        .accessibility_label("Entrar no GitHub")
                        .loading(is_waiting && self.code.is_none())
                        .on_click(cx.listener(|this, _, window, cx| this.enter(window, cx))),
                ),
        )
        .child(
            h_flex().child(
                Self::link_button("token-page", "Criar um token no GitHub", self.site.token_page())
                    .xsmall(),
            ),
        )
        .child(
            div()
                .text_xs()
                .text_color(muted)
                .child("O token fica no chaveiro do sistema. Ele precisa da permissão “repo”."),
        )
        .into_any_element()
    }
}
