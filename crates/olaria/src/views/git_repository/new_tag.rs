//! "Nova marca" without a window (OLARIA-062): the name and, if it is worth one, a message.

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::vcs::git::{Commit, NewTag, References, check_branch_name};

use super::GitRepositoryPanel;
use crate::{assets::AppIcon, theme::accents, views::editor::GitEvent};

/// `None` when it was given up.
pub struct NewTagEvent(Option<NewTag>);

pub struct NewTagForm {
    name: Entity<InputState>,
    message: Entity<InputState>,
    commit: Commit,
    /// The names already in use.
    taken: Vec<String>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<NewTagEvent> for NewTagForm {}

impl NewTagForm {
    fn new(
        references: &References,
        commit: Commit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = |hint| cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let (name, message) = (field("v1.0.0"), field("Mensagem (opcional)"));
        let subscriptions = [&name, &message].map(|field| {
            cx.subscribe(field, |this, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(cx),
                InputEvent::Change => cx.notify(),
                InputEvent::Focus | InputEvent::Blur => {}
            })
        });
        name.update(cx, |name, cx| name.focus(window, cx));
        let taken = references.tags.iter().map(|it| it.name.clone()).collect();
        Self { name, message, commit, taken, _subscriptions: subscriptions }
    }

    /// The tag to create, or what is wrong with the name.
    fn read(&self, cx: &App) -> Result<NewTag, String> {
        let name = self.name.read(cx).value().trim().to_owned();
        check_branch_name(&name)?;
        if self.taken.contains(&name) {
            return Err(format!("Já existe uma marca chamada {name}."));
        }
        let message = self.message.read(cx).value().trim().to_owned();
        Ok(NewTag { name, message, target: self.commit.hash.clone() })
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if let Ok(tag) = self.read(cx) {
            cx.emit(NewTagEvent(Some(tag)));
        }
    }
}

impl Render for NewTagForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = cx.theme().danger;
        let read = self.read(cx);
        let is_ready = read.is_ok();
        // An empty field needs no complaint.
        let problem = read.err().filter(|_| !self.name.read(cx).value().is_empty());
        let buttons = h_flex()
            .gap_1()
            .child(
                Button::new("create-tag")
                    .primary()
                    .xsmall()
                    .label("Criar")
                    .accessibility_label("Criar marca")
                    .disabled(!is_ready)
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
            )
            .child(
                Button::new("cancel-tag")
                    .ghost()
                    .xsmall()
                    .label("Cancelar")
                    .accessibility_label("Cancelar nova marca")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(NewTagEvent(None)))),
            );
        let place = format!("em {}: {}", self.commit.short_hash(), self.commit.subject);
        v_flex()
            .id("new-tag")
            .p_2()
            .gap_1p5()
            .bg(cx.theme().list_active)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(NewTagEvent(None));
                }
            }))
            .child(
                Input::new(&self.name)
                    .id("new-tag-name")
                    .small()
                    .aria_label("Nome da nova marca")
                    .prefix(Icon::new(AppIcon::Tag).small().text_color(accents(cx).amber))
                    .when(problem.is_some(), |input| input.border_color(danger)),
            )
            .children(problem.map(|problem| {
                let text = div().id("new-tag-problem").aria_label(problem.clone());
                text.text_xs().text_color(danger).child(problem).test_support()
            }))
            .child(
                Input::new(&self.message)
                    .id("new-tag-message")
                    .small()
                    .aria_label("Mensagem da nova marca"),
            )
            .child(div().text_xs().text_color(cx.theme().muted_foreground).truncate().child(place))
            .child(buttons)
    }
}

impl GitRepositoryPanel {
    /// "Nova marca", on top of the tree.
    pub(super) fn start_tag(
        &mut self,
        commit: Commit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = cx.new(|cx| NewTagForm::new(&self.references, commit, window, cx));
        let subscription = cx.subscribe(&form, |this, _, NewTagEvent(tag), cx| {
            this.new_tag = None;
            if let Some(tag) = tag.clone() {
                cx.emit(GitEvent::CreateTag(tag));
            }
            cx.notify();
        });
        self.new_branch = None;
        self.new_tag = Some((form, subscription));
        self.reveal_branches();
        cx.notify();
    }
}
