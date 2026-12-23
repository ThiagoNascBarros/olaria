//! Pull requests of GitHub (OLARIA-063), in a tab: entering, the list, one of them with its
//! conversations, and creating one. It talks to GitHub by itself; what changes the repository goes
//! out as a [`GitEvent`].

mod create;
mod list;
mod pull;
mod review;
mod sign_in;

use std::time::Duration;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, TestSupportExt as _,
    UniformListScrollHandle, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::InputState,
        v_flex,
    },
    div,
};
use jiff::{Timestamp, tz::TimeZone};
use olaria_core::{
    hosting::github::{Account, DeviceCode, GitHub, GitHubError, Pull, Site, Slug},
    vcs::git::{Remote, Repository},
};

use crate::{
    assets::AppIcon,
    theme::editor_background,
    views::editor::{GitEvent, GitPanel},
};

/// What the tab shows once someone entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullsPage {
    List,
    Pull,
    New,
    Account,
}

/// The repository, where its pull requests are.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    repository: Repository,
    remote: String,
    slug: Slug,
}

pub struct PullsPanel {
    git: Entity<GitPanel>,
    site: Site,
    /// `None` when the repository is not on GitHub.
    place: Option<Place>,
    account: Option<Account>,
    /// Whether the keyring was already asked who entered before.
    has_looked: bool,
    token: Entity<InputState>,
    /// What to type in the browser, while Olaria waits for it.
    code: Option<DeviceCode>,
    entering: Option<Task<()>>,
    page: PullsPage,
    pulls: Vec<Pull>,
    filter: list::Filter,
    scroll: UniformListScrollHandle,
    open: Option<pull::OpenPull>,
    new: Option<create::NewForm>,
    problem: Option<SharedString>,
    /// One request at a time: a newer one is what the user wants to see.
    working: Option<Task<()>>,
    focus_handle: FocusHandle,
}

impl EventEmitter<GitEvent> for PullsPanel {}
impl EventEmitter<PanelEvent> for PullsPanel {}

/// The remote that is on the site, `origin` before the others.
pub fn hosted<'a>(site: &Site, remotes: &'a [Remote]) -> Option<(&'a Remote, Slug)> {
    let (first, others): (Vec<_>, Vec<_>) = remotes.iter().partition(|it| it.name == "origin");
    first.into_iter().chain(others).find_map(|it| Some((it, site.repository(&it.fetch)?)))
}

fn time_text(time: Timestamp) -> String {
    time.to_zoned(TimeZone::system()).strftime("%d/%m/%Y %H:%M").to_string()
}

impl PullsPanel {
    pub fn new(
        git: Entity<GitPanel>,
        site: Site,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let token = Self::token_field(window, cx);
        cx.observe_in(&git, window, |this, _, window, cx| {
            this.follow_branch(window, cx);
            cx.notify();
        })
        .detach();
        Self {
            git,
            site,
            place: None,
            account: None,
            has_looked: false,
            token,
            code: None,
            entering: None,
            page: PullsPage::List,
            pulls: Vec::new(),
            filter: list::Filter::All,
            scroll: UniformListScrollHandle::new(),
            open: None,
            new: None,
            problem: None,
            working: None,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn account(&self) -> Option<&Account> {
        self.account.as_ref()
    }

    pub fn set_place(
        &mut self,
        repository: Repository,
        remotes: &[Remote],
        cx: &mut Context<Self>,
    ) {
        let place = hosted(&self.site, remotes).map(|(remote, slug)| Place {
            repository,
            remote: remote.name.clone(),
            slug,
        });
        if self.place != place {
            self.working = None;
            self.place = place;
            self.pulls.clear();
            (self.open, self.new) = (None, None);
            cx.notify();
        }
    }

    /// Goes to a page and reads what it shows.
    pub fn go(&mut self, page: PullsPage, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        self.problem = None;
        self.working = None;
        cx.notify();
        if self.account.is_none() {
            return self.look(window, cx);
        }
        if self.place.is_none() {
            return;
        }
        match page {
            PullsPage::List => self.load_list(window, cx),
            PullsPage::Pull => self.load_pull(window, cx),
            PullsPage::New => self.start_new(window, cx),
            PullsPage::Account => {}
        }
    }

    /// Asks GitHub for something and does `then` with the answer.
    fn ask<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&GitHub, &Place) -> Result<T, GitHubError> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let (Some(account), Some(place)) = (&self.account, self.place.clone()) else { return };
        let github = account.github.clone();
        let asking = cx.background_spawn(async move { work(&github, &place) });
        self.problem = None;
        self.working = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = asking.await;
            this.update_in(cx, |this, window, cx| {
                this.working = None;
                match answer {
                    Ok(answer) => then(this, answer, window, cx),
                    Err(error) => {
                        if matches!(error, GitHubError::SignedOut) {
                            this.account = None;
                        }
                        this.problem = Some(error.to_string().into());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn is_working(&self) -> bool {
        self.working.is_some()
    }

    /// Whether the tab can show what is on GitHub, or why it cannot.
    fn render_page(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.account.is_none() || self.page == PullsPage::Account {
            return self.render_account(cx);
        }
        if self.place.is_none() {
            let text = "Este repositório não tem um remoto no GitHub.";
            return div()
                .p_3()
                .text_color(cx.theme().muted_foreground)
                .child(text)
                .into_any_element();
        }
        match self.page {
            PullsPage::List | PullsPage::Account => self.render_list(cx),
            PullsPage::Pull => self.render_pull(cx),
            PullsPage::New => self.render_new(cx),
        }
    }

    /// The way back to the list, before the title of a page.
    fn back_button(cx: &mut Context<Self>) -> Button {
        Button::new("back-to-pulls")
            .ghost()
            .small()
            .icon(Icon::new(AppIcon::ArrowLeft))
            .tooltip("Todas as pull requests")
            .accessibility_label("Voltar para as pull requests")
            .on_click(cx.listener(|this, _, window, cx| this.go(PullsPage::List, window, cx)))
    }

    fn link_button(id: &'static str, label: &'static str, address: String) -> Button {
        Button::new(id)
            .ghost()
            .small()
            .icon(Icon::new(AppIcon::Globe))
            .label(label)
            .on_click(move |_, _, cx| cx.open_url(&address))
    }

    /// The bar of a page.
    fn bar(cx: &App) -> gpui_kit::Div {
        let bar = h_flex().flex_none().px_2().py_1().gap_2().border_b_1();
        bar.border_color(cx.theme().border)
    }

    fn render_problem(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let problem = self.problem.clone()?;
        let danger = cx.theme().danger;
        let text = div().id("pulls-problem").aria_label(problem.clone()).flex_1().min_w_0();
        let retry = Button::new("retry-pulls")
            .ghost()
            .xsmall()
            .label("Tentar de novo")
            .disabled(self.is_working())
            .on_click(cx.listener(|this, _, window, cx| this.go(this.page, window, cx)));
        let bar = h_flex().flex_none().px_3().py_1().gap_2().text_color(danger);
        let bar = bar.child(text.child(problem).test_support());
        // Without an account, what to do is right below.
        Some(bar.children(self.account.is_some().then_some(retry)).into_any_element())
    }
}

/// What someone said, in Markdown, under who and when.
fn said(
    id: impl Into<gpui_kit::ElementId>,
    title: String,
    body: String,
    cx: &App,
) -> gpui_kit::Div {
    let muted = cx.theme().muted_foreground;
    let head = div().text_xs().text_color(muted).child(title);
    let text = gpui_kit::component::text::TextView::markdown(id, body).selectable(true);
    v_flex().gap_1().child(head).child(text)
}

impl BasePanel for PullsPanel {
    fn panel_name(&self) -> &'static str {
        "pull-requests"
    }

    fn closable(&self, _: &App) -> bool {
        true
    }
}

impl Panel for PullsPanel {
    /// The name on the document tab bar, which draws its own tabs.
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Pull Requests".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Pull Requests"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for PullsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PullsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .children(self.render_problem(cx))
            .child(div().flex_1().min_h_0().child(self.render_page(cx)))
    }
}
