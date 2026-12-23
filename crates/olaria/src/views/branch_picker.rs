//! The list of branches that drops from the Git panel and from the status bar (OLARIA-057): search,
//! switch and create. One for both places, open in one at a time.

use std::ops::Range;

use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        popover::Popover,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    uniform_list,
};
use olaria_core::vcs::git::{Checkout, References, Repository};

use super::{
    editor::GitEvent,
    git_repository::{BranchRow, NewBranchEvent, NewBranchForm, branch_rows, distance},
};
use crate::{
    assets::AppIcon,
    theme::{accents, ui, ui_px},
};

const ROW: f32 = 26.;
const MOST_ROWS: usize = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerPlace {
    Panel,
    StatusBar,
}

pub struct BranchPicker {
    repository: Option<Repository>,
    references: References,
    open: Option<PickerPlace>,
    search: Entity<InputState>,
    form: Option<(Entity<NewBranchForm>, Subscription)>,
    loading: Option<Task<()>>,
    _subscription: Subscription,
}

impl EventEmitter<GitEvent> for BranchPicker {}

impl BranchPicker {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Buscar branches"));
        let subscription =
            cx.subscribe(&search, |this: &mut Self, _, event: &InputEvent, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    let target = this.rows(cx).iter().find_map(|row| this.target(row));
                    target.into_iter().for_each(|target| this.pick(target, cx));
                }
                InputEvent::Focus | InputEvent::Blur => {}
            });
        Self {
            repository: None,
            references: References::default(),
            open: None,
            search,
            form: None,
            loading: None,
            _subscription: subscription,
        }
    }

    pub fn set_repository(&mut self, repository: Option<Repository>) {
        self.repository = repository;
    }

    fn set_open(&mut self, open: Option<PickerPlace>, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == open {
            return;
        }
        self.open = open;
        self.form = None;
        cx.notify();
        let Some(repository) = self.repository.clone().filter(|_| open.is_some()) else { return };
        self.search.update(cx, |search, cx| {
            search.set_value("", window, cx);
            search.focus(window, cx);
        });
        // Only read when the list opens: it compares each branch with its server.
        let reading = cx.background_spawn(async move { repository.references() });
        self.loading = Some(cx.spawn(async move |this, cx| {
            if let Ok(references) = reading.await {
                this.update(cx, |this, cx| {
                    this.references = references;
                    cx.notify();
                })
                .ok();
            }
        }));
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = None;
        self.form = None;
        cx.notify();
    }

    fn pick(&mut self, target: Checkout, cx: &mut Context<Self>) {
        self.close(cx);
        cx.emit(GitEvent::Switch(target));
    }

    fn rows(&self, cx: &App) -> Vec<BranchRow> {
        branch_rows(&self.references, &self.search.read(cx).value(), |_| false)
    }

    /// What a row checks out; `None` for a title and for the branch in use.
    fn target(&self, row: &BranchRow) -> Option<Checkout> {
        match row {
            BranchRow::Group { .. } => None,
            BranchRow::Local(index) => {
                let branch = self.references.local.get(*index).filter(|it| !it.is_current)?;
                Some(Checkout::Branch(branch.name.clone()))
            }
            BranchRow::Remote(index) => {
                let branch = self.references.remote.get(*index)?;
                let (remote, name) = (branch.remote.clone(), branch.name.clone());
                Some(Checkout::Remote { remote, name })
            }
            BranchRow::Tag(index) => {
                Some(Checkout::Detached(self.references.tags.get(*index)?.name.clone()))
            }
        }
    }

    fn start_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| NewBranchForm::new(&self.references, None, window, cx));
        let subscription = cx.subscribe(&form, |this, _, event: &NewBranchEvent, cx| match event {
            NewBranchEvent::Create(new) => {
                this.close(cx);
                cx.emit(GitEvent::CreateBranch(new.clone()));
            }
            NewBranchEvent::Cancel => {
                this.form = None;
                cx.notify();
            }
        });
        self.form = Some((form, subscription));
        cx.notify();
    }

    fn render_row(&self, at: usize, row: &BranchRow, cx: &mut Context<Self>) -> AnyElement {
        let colors = accents(cx);
        let muted = cx.theme().muted_foreground;
        let line = h_flex().id(("picker-row", at)).w_full().h(ui(ROW)).px_2().gap_1p5();
        let (icon, color, name, note, is_current) = match row {
            BranchRow::Group { name, .. } => {
                return line.font_semibold().child(name.clone()).into_any_element();
            }
            BranchRow::Local(index) => {
                let Some(it) = self.references.local.get(*index) else {
                    return line.into_any_element();
                };
                let icon = if it.is_current { AppIcon::Checkmark } else { AppIcon::Branch };
                (icon, colors.clay, it.name.clone(), distance(it), it.is_current)
            }
            BranchRow::Remote(index) => {
                let Some(it) = self.references.remote.get(*index) else {
                    return line.into_any_element();
                };
                (AppIcon::Branch, colors.blue, it.full_name(), String::new(), false)
            }
            BranchRow::Tag(index) => {
                let Some(it) = self.references.tags.get(*index) else {
                    return line.into_any_element();
                };
                (AppIcon::Tag, colors.amber, it.name.clone(), String::new(), false)
            }
        };
        let target = self.target(row);
        line.pl_4()
            .rounded(cx.theme().radius)
            .aria_label(format!("Ir para {name}"))
            .when(target.is_some(), |line| line.hover(|it| it.bg(cx.theme().list_hover)))
            .child(Icon::new(icon).small().flex_none().text_color(color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(is_current, |name| name.font_semibold())
                    .child(name),
            )
            .child(div().flex_none().text_xs().text_color(muted).child(note))
            .on_click(cx.listener(move |this, _, _, cx| {
                target.iter().for_each(|target| this.pick(target.clone(), cx));
            }))
            .test_support()
            .into_any_element()
    }
}

/// The button with the list that drops from it.
pub fn branch_popover(
    picker: &Entity<BranchPicker>,
    place: PickerPlace,
    trigger: Button,
    cx: &App,
) -> Popover {
    let (changed, shown) = (picker.clone(), picker.clone());
    let (id, anchor) = match place {
        PickerPlace::Panel => ("branches-panel", Anchor::TopLeft),
        PickerPlace::StatusBar => ("branches-status", Anchor::BottomRight),
    };
    Popover::new(id)
        .anchor(anchor)
        .open(picker.read(cx).open == Some(place))
        .on_open_change(move |open, window, cx| {
            let place = open.then_some(place);
            changed.update(cx, |picker, cx| picker.set_open(place, window, cx));
        })
        .track_focus(&picker.focus_handle(cx))
        .trigger(trigger)
        .p_1()
        .content(move |_, _, _| shown.clone())
}

impl Focusable for BranchPicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

impl Render for BranchPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows(cx);
        let count = rows.len();
        let command = |id: &'static str, icon, label: &'static str| {
            Button::new(id)
                .ghost()
                .small()
                .w_full()
                .accessibility_label(SharedString::from(label))
                .child(h_flex().w_full().gap_2().child(Icon::new(icon).small()).child(label))
        };
        let body = v_flex().w(ui(300.)).gap_1().text_size(ui(13.));
        if let Some((form, _)) = &self.form {
            return body.child(form.clone());
        }
        body.child(
            Input::new(&self.search)
                .id("picker-search")
                .small()
                .aria_label("Buscar branches")
                .prefix(Icon::new(IconName::Search).small()),
        )
        .child(
            command("picker-new", AppIcon::Add, "Nova branch")
                .on_click(cx.listener(|this, _, window, cx| this.start_branch(window, cx))),
        )
        .child(command("picker-manage", AppIcon::History, "Gerenciar branches").on_click(
            cx.listener(|this, _, _, cx| {
                this.close(cx);
                cx.emit(GitEvent::ShowRepository);
            }),
        ))
        .child(div().h(ui(1.)).bg(cx.theme().border))
        .child(match count {
            0 if self.references == References::default() => div()
                .p_2()
                .text_color(cx.theme().muted_foreground)
                .child("Este repositório ainda não tem commits.")
                .into_any_element(),
            0 => div()
                .p_2()
                .text_color(cx.theme().muted_foreground)
                .child("Nenhuma branch com esse nome.")
                .into_any_element(),
            _ => uniform_list(
                "picker-rows",
                count,
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    let shown = rows.get(range.clone()).unwrap_or_default();
                    range.zip(shown).map(|(at, row)| this.render_row(at, row, cx)).collect()
                }),
            )
            .w_full()
            .h(ui_px(ROW, cx) * count.min(MOST_ROWS))
            .into_any_element(),
        })
    }
}
