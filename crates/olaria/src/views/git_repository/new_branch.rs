//! "Nova branch" without a window (OLARIA-057): the name, where it starts and whether to switch to
//! it, on top of a list of branches.

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::vcs::git::{NewBranch, References, check_branch_name, short_revision};

use crate::{assets::AppIcon, theme::accents};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewBranchEvent {
    Create(NewBranch),
    Cancel,
}

pub struct NewBranchForm {
    name: Entity<InputState>,
    base: String,
    /// Where it can start.
    bases: Vec<String>,
    /// The names already in use.
    taken: Vec<String>,
    checkout: bool,
    _subscription: Subscription,
}

impl EventEmitter<NewBranchEvent> for NewBranchForm {}

impl NewBranchForm {
    /// Without `base`, it starts from what is checked out.
    pub fn new(
        references: &References,
        base: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("feature/nome"));
        let subscription =
            cx.subscribe(&name, |this: &mut Self, _, event: &InputEvent, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(cx),
                InputEvent::Change => cx.notify(),
                InputEvent::Focus | InputEvent::Blur => {}
            });
        name.update(cx, |name, cx| name.focus(window, cx));
        let taken: Vec<_> = references.local.iter().map(|it| it.name.clone()).collect();
        let mut bases = taken.clone();
        bases.extend(references.remote.iter().map(|it| it.full_name()));
        bases.extend(references.tags.iter().map(|it| it.name.clone()));
        let current = references.current().map(|it| it.name.clone());
        let base = base.or(current).unwrap_or_else(|| "HEAD".into());
        Self { name, base, bases, taken, checkout: true, _subscription: subscription }
    }

    /// What is wrong with the name, once there is one.
    fn problem(&self, cx: &App) -> Option<String> {
        let name = self.name.read(cx).value();
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        match check_branch_name(name) {
            Err(problem) => Some(problem.into()),
            Ok(()) if self.taken.iter().any(|it| it == name) => {
                Some(format!("Já existe uma branch chamada {name}."))
            }
            Ok(()) => None,
        }
    }

    fn can_submit(&self, cx: &App) -> bool {
        !self.name.read(cx).value().trim().is_empty() && self.problem(cx).is_none()
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.can_submit(cx) {
            let name = self.name.read(cx).value().trim().to_owned();
            let (base, checkout) = (self.base.clone(), self.checkout);
            cx.emit(NewBranchEvent::Create(NewBranch { name, base, checkout }));
        }
    }
}

impl Render for NewBranchForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = self.problem(cx);
        let danger = cx.theme().danger;
        let this = cx.weak_entity();
        let (base, bases) = (self.base.clone(), self.bases.clone());
        let base = Button::new("branch-base")
            .outline()
            .xsmall()
            .label(format!("de {}", short_revision(&base)))
            .accessibility_label("Base da nova branch")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let menu = menu.scrollable(true).max_h(px(320.));
                bases.iter().fold(menu, |menu, name| {
                    let (this, picked) = (this.clone(), name.clone());
                    menu.item(PopupMenuItem::new(name.clone()).checked(*name == base).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                this.base.clone_from(&picked);
                                cx.notify();
                            })
                            .ok();
                        },
                    ))
                })
            });
        v_flex()
            .id("new-branch")
            .p_2()
            .gap_1p5()
            .bg(cx.theme().list_active)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    cx.emit(NewBranchEvent::Cancel);
                }
            }))
            .child(
                Input::new(&self.name)
                    .id("new-branch-name")
                    .small()
                    .aria_label("Nome da nova branch")
                    .prefix(Icon::new(AppIcon::Branch).small().text_color(accents(cx).clay))
                    .when(problem.is_some(), |input| input.border_color(danger)),
            )
            .children(problem.map(|problem| {
                div()
                    .id("new-branch-problem")
                    .aria_label(problem.clone())
                    .text_xs()
                    .text_color(danger)
                    .child(problem)
                    .test_support()
            }))
            .child(h_flex().child(base))
            .child(
                Checkbox::new("new-branch-checkout")
                    .label("Fazer checkout")
                    .checked(self.checkout)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.checkout = *checked;
                        cx.notify();
                    })),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new("create-branch")
                            .primary()
                            .xsmall()
                            .label("Criar")
                            .accessibility_label("Criar branch")
                            .disabled(!self.can_submit(cx))
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    )
                    .child(
                        Button::new("cancel-branch")
                            .ghost()
                            .xsmall()
                            .label("Cancelar")
                            .accessibility_label("Cancelar nova branch")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(NewBranchEvent::Cancel))),
                    ),
            )
    }
}
