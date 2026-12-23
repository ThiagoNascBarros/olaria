//! "Configurações do Git" (OLARIA-061): the remotes, edited in their own rows, how to receive from
//! the server and who keeps the passwords. In a tab; only shows data and emits events.

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
};
use olaria_core::{
    config::settings::GitOptions,
    vcs::git::{Configuration, Remote, check_address},
};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
    views::editor::{GitEvent, GitPanel},
};

/// The row with fields: of a remote, by its name, or of a new one.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Editing {
    New,
    Remote(String),
}

pub struct GitSettingsPanel {
    git: Entity<GitPanel>,
    configuration: Configuration,
    options: GitOptions,
    editing: Option<Editing>,
    /// The remote waiting for a confirmation to be removed.
    removing: Option<String>,
    name: Entity<InputState>,
    fetch: Entity<InputState>,
    push: Entity<InputState>,
    problem: Option<SharedString>,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 4],
}

impl EventEmitter<GitEvent> for GitSettingsPanel {}
impl EventEmitter<PanelEvent> for GitSettingsPanel {}

impl GitSettingsPanel {
    pub fn new(git: Entity<GitPanel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut field = |placeholder: &'static str| {
            let input =
                cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).clean_on_escape());
            let subscription = cx.subscribe_in(
                &input,
                window,
                |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.save(window, cx),
                    InputEvent::Change => {
                        this.problem = None;
                        cx.notify();
                    }
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            );
            (input, subscription)
        };
        let (name, on_name) = field("origin");
        let (fetch, on_fetch) = field("https://github.com/usuario/repositorio.git");
        let (push, on_push) = field("O mesmo");
        Self {
            _subscriptions: [on_name, on_fetch, on_push, cx.observe(&git, |_, _, cx| cx.notify())],
            git,
            configuration: Configuration::default(),
            options: GitOptions::default(),
            editing: None,
            removing: None,
            name,
            fetch,
            push,
            problem: None,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn remotes(&self) -> &[Remote] {
        &self.configuration.remotes
    }

    pub fn set(
        &mut self,
        configuration: Configuration,
        options: GitOptions,
        cx: &mut Context<Self>,
    ) {
        if self.configuration != configuration || self.options != options {
            (self.configuration, self.options) = (configuration, options);
            cx.notify();
        }
    }

    fn edit(
        &mut self,
        editing: Editing,
        remote: &Remote,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let push = remote.push.clone().unwrap_or_default();
        for (input, text) in [
            (&self.name, remote.name.clone()),
            (&self.fetch, remote.fetch.clone()),
            (&self.push, push),
        ] {
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        let first = if editing == Editing::New { &self.name } else { &self.fetch };
        first.update(cx, |input, cx| input.focus(window, cx));
        self.editing = Some(editing);
        self.removing = None;
        self.problem = None;
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let push = Some(text(&self.push)).filter(|push| !push.is_empty());
        let remote = Remote { name: text(&self.name), fetch: text(&self.fetch), push };
        let previous = match &self.editing {
            Some(Editing::Remote(name)) => Some(name.clone()),
            Some(Editing::New) => None,
            None => return,
        };
        let is_taken = previous.as_ref() != Some(&remote.name)
            && self.configuration.remotes.iter().any(|it| it.name == remote.name);
        let problem = match () {
            () if remote.name.is_empty() => Some("Informe o nome do remoto.".to_owned()),
            () if is_taken => Some(format!("Já existe um remoto chamado {}.", remote.name)),
            () => check_address(&remote.fetch)
                .and_then(|()| remote.push.as_deref().map_or(Ok(()), check_address))
                .err()
                .map(Into::into),
        };
        if let Some(problem) = problem {
            self.problem = Some(problem.into());
            return cx.notify();
        }
        self.editing = None;
        self.focus_handle.focus(window, cx);
        cx.emit(GitEvent::SaveRemote { previous, remote });
        cx.notify();
    }

    fn render_header(&self, cx: &App) -> impl IntoElement + use<> {
        let title = |label: &'static str| div().flex_1().min_w_0().child(label);
        h_flex()
            .h(ui(28.))
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .text_color(cx.theme().muted_foreground)
            .child(div().w(ui(140.)).flex_none().child("Nome"))
            .child(title("Buscar de"))
            .child(title("Enviar para"))
            .child(div().w(ui(170.)).flex_none())
    }

    fn render_remote(&self, remote: &Remote, cx: &mut Context<Self>) -> AnyElement {
        let name = remote.name.clone();
        if self.editing == Some(Editing::Remote(name.clone())) {
            return self.render_fields(cx);
        }
        let muted = cx.theme().muted_foreground;
        let is_busy = self.git.read(cx).is_busy();
        let cell = |text: SharedString| div().flex_1().min_w_0().truncate().child(text);
        let push = match &remote.push {
            Some(push) => cell(push.clone().into()),
            None => cell("O mesmo".into()).text_color(muted),
        };
        let actions = match self.removing.as_ref() == Some(&name) {
            true => {
                let removed = name.clone();
                [
                    Button::new("confirm-remove")
                        .danger()
                        .label("Remover")
                        .accessibility_label(format!("Confirmar remoção de {name}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.removing = None;
                            cx.emit(GitEvent::RemoveRemote(removed.clone()));
                        })),
                    Button::new("keep-remote").ghost().label("Cancelar").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.removing = None;
                            cx.notify();
                        },
                    )),
                ]
            }
            false => {
                let (edited, removed) = (remote.clone(), name.clone());
                [
                    Button::new("edit-remote")
                        .ghost()
                        .icon(Icon::new(AppIcon::Edit))
                        .label("Editar")
                        .accessibility_label(format!("Editar o remoto {name}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let editing = Editing::Remote(edited.name.clone());
                            this.edit(editing, &edited, window, cx);
                        })),
                    Button::new("remove-remote")
                        .ghost()
                        .icon(Icon::new(AppIcon::Delete))
                        .label("Remover")
                        .accessibility_label(format!("Remover o remoto {name}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.removing = Some(removed.clone());
                            this.editing = None;
                            cx.notify();
                        })),
                ]
            }
        };
        h_flex()
            .id(SharedString::from(format!("remote-{name}")))
            .aria_label(format!("Remoto: {name}"))
            .min_h(ui(34.))
            .px_3()
            .gap_3()
            .hover(|row| row.bg(cx.theme().list_hover))
            .child(div().w(ui(140.)).flex_none().truncate().font_semibold().child(name))
            .child(cell(remote.fetch.clone().into()))
            .child(push)
            .child(
                h_flex()
                    .w(ui(170.))
                    .flex_none()
                    .justify_end()
                    .gap_1()
                    .children(actions.map(|button| button.xsmall().disabled(is_busy))),
            )
            .test_support()
            .into_any_element()
    }

    fn render_fields(&self, cx: &mut Context<Self>) -> AnyElement {
        let field = |id: &'static str, label: &'static str, input: &Entity<InputState>| {
            Input::new(input).id(id).small().aria_label(label).bg(editor_background(cx))
        };
        let problem = self.problem.clone();
        v_flex()
            .py_1()
            .bg(cx.theme().list_active)
            .child(
                h_flex()
                    .min_h(ui(34.))
                    .px_3()
                    .gap_3()
                    .child(div().w(ui(140.)).flex_none().child(field(
                        "remote-name",
                        "Nome do remoto",
                        &self.name,
                    )))
                    .child(div().flex_1().min_w_0().child(field(
                        "remote-fetch",
                        "Endereço para buscar",
                        &self.fetch,
                    )))
                    .child(div().flex_1().min_w_0().child(field(
                        "remote-push",
                        "Endereço para enviar",
                        &self.push,
                    )))
                    .child(
                        h_flex()
                            .w(ui(170.))
                            .flex_none()
                            .justify_end()
                            .gap_1()
                            .child(
                                Button::new("save-remote")
                                    .primary()
                                    .xsmall()
                                    .label("Salvar")
                                    .accessibility_label("Salvar remoto")
                                    .disabled(self.git.read(cx).is_busy())
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.save(window, cx)),
                                    ),
                            )
                            .child(
                                Button::new("discard-remote")
                                    .ghost()
                                    .xsmall()
                                    .label("Cancelar")
                                    .accessibility_label("Cancelar edição do remoto")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.editing = None;
                                        this.problem = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .children(problem.map(|problem| {
                div()
                    .id("remote-problem")
                    .aria_label(problem.clone())
                    .px_3()
                    .pb_1()
                    .text_color(cx.theme().danger)
                    .child(problem)
                    .test_support()
            }))
            .into_any_element()
    }

    fn render_remotes(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let remotes = self.configuration.remotes.clone();
        let is_new = self.editing == Some(Editing::New);
        let mut rows: Vec<_> = remotes.iter().map(|it| self.render_remote(it, cx)).collect();
        if is_new {
            rows.push(self.render_fields(cx));
        }
        let is_empty = rows.is_empty();
        v_flex()
            .gap_2()
            .child(div().text_lg().font_semibold().child("Remotos"))
            .child(
                v_flex()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius)
                    .child(self.render_header(cx))
                    .children(is_empty.then(|| {
                        div()
                            .p_3()
                            .text_color(cx.theme().muted_foreground)
                            .child("Este repositório ainda não está ligado a nenhum servidor.")
                    }))
                    .children(rows),
            )
            .child(
                h_flex().child(
                    Button::new("add-remote")
                        .outline()
                        .small()
                        .icon(Icon::new(AppIcon::Add))
                        .label("Adicionar")
                        .accessibility_label("Adicionar remoto")
                        .disabled(is_new)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            // The first one is almost always called this.
                            let name = if this.remotes().is_empty() { "origin" } else { "" };
                            let remote = Remote { name: name.into(), ..Remote::default() };
                            this.edit(Editing::New, &remote, window, cx);
                        })),
                ),
            )
    }

    fn render_options(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let options = self.options;
        let option = |id: &'static str,
                      label: &'static str,
                      checked: bool,
                      change: fn(&mut GitOptions, bool)| {
            Checkbox::new(id).label(label).checked(checked).on_click(cx.listener(
                move |_, checked: &bool, _, cx| {
                    let mut options = options;
                    change(&mut options, *checked);
                    cx.emit(GitEvent::SetOptions(options));
                },
            ))
        };
        v_flex()
            .gap_2()
            .child(div().text_lg().font_semibold().child("Receber do servidor"))
            .child(option(
                "rebase-on-pull",
                "Rebase da branch local ao puxar",
                options.rebase_on_pull,
                |options, value| options.rebase_on_pull = value,
            ))
            .child(option(
                "prune",
                "Remover branches remotas que saíram do servidor ao buscar",
                options.prune,
                |options, value| options.prune = value,
            ))
            .child(div().pt_2().text_lg().font_semibold().child("No editor"))
            .child(option(
                "inline-blame",
                "Mostrar blame na linha atual",
                options.inline_blame,
                |options, value| options.inline_blame = value,
            ))
    }

    fn render_credentials(&self, cx: &App) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let content = match &self.configuration.credential_helper {
            Some(helper) => {
                div().child(format!("O Git guarda as senhas com o auxiliar “{helper}”."))
            }
            None => v_flex()
                .gap_1()
                .child("O Git não tem onde guardar as senhas e pergunta a cada operação.")
                .child(div().text_color(muted).child(
                    "Para usar o chaveiro do sistema, instale o git-credential-libsecret e rode:",
                ))
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .font_family(cx.theme().mono_font_family.clone())
                        .bg(cx.theme().muted)
                        .rounded(cx.theme().radius)
                        .child("git config --global credential.helper libsecret"),
                ),
        };
        v_flex()
            .gap_2()
            .child(div().text_lg().font_semibold().child("Credenciais"))
            .child(h_flex().child(content))
    }
}

impl BasePanel for GitSettingsPanel {
    fn panel_name(&self) -> &'static str {
        "git-settings"
    }

    fn closable(&self, _: &App) -> bool {
        true
    }
}

impl Panel for GitSettingsPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Configurações do Git".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Configurações do Git"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for GitSettingsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for GitSettingsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("git-settings")
            .key_context("GitSettings")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(editor_background(cx))
            .child(
                div().size_full().overflow_y_scrollbar().child(
                    v_flex()
                        .w_full()
                        .max_w(ui(1000.))
                        .p_6()
                        .gap_8()
                        .child(self.render_remotes(cx))
                        .child(self.render_options(cx))
                        .child(self.render_credentials(cx)),
                ),
            )
    }
}
