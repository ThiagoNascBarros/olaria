//! "Repositório Git" (OLARIA-056): the branches, the history with its graph and the details of a
//! commit, in a tab. It reads the repository by itself, a page at a time, and emits what changes
//! it as [`GitEvent`]s.

mod bar;
mod branch_actions;
mod branches;
mod commit_actions;
mod compare;
mod details;
mod file;
mod history;
mod new_branch;
mod new_tag;

pub use branch_actions::distance;
pub use branches::{BranchRow, branch_rows};
pub use compare::ComparePanel;
pub use file::FileHistory;
pub use new_branch::{NewBranchEvent, NewBranchForm};

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::Duration,
};

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, ScrollStrategy,
    SharedString, Size, Styled as _, Subscription, Task, UniformListScrollHandle, Window,
    component::{
        ActiveTheme as _, Icon,
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        input::{InputEvent, InputState},
        menu::{PopupMenu, PopupMenuItem},
        resizable::{ResizablePanel, h_resizable, resizable_panel, v_resizable},
        v_flex,
    },
    container_query, div,
    prelude::FluentBuilder as _,
};
use olaria_core::vcs::git::{
    Commit, CommitDetails, GitError, Graph, GraphRow, LogEntry, LogMatch, LogQuery, LogScope,
    References, Repository,
};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui_px},
    views::{
        arrangement::{pane, remember},
        editor::{GitEvent, GitPanel},
        responsive::WidthClass,
    },
};

/// Commits read at a time.
const PAGE: usize = 500;
/// How close to the end the next page starts to load.
const AHEAD: usize = 60;
const SEARCH_DELAY: Duration = Duration::from_millis(250);

/// Commits that only one side has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Traffic {
    Incoming,
    Outgoing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Section(Traffic),
    Exchanged(Traffic, usize),
    Commit(usize),
}

/// A branch or a tag next to the message of its commit.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RefLabel {
    text: SharedString,
    kind: LabelKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LabelKind {
    Current,
    Local,
    Remote,
    Tag,
}

/// What a page brings: what was read before it stays, unless the list started over.
struct Page {
    entries: Vec<LogEntry>,
    complete: bool,
}

pub struct GitRepositoryPanel {
    git: Entity<GitPanel>,
    repository: Option<Repository>,
    /// What the references were when they were read, to know when to read them again.
    state: String,
    references: References,
    labels: HashMap<String, Vec<RefLabel>>,
    /// The branch or tag whose history shows, with its full name. `None`: what is checked out.
    reference: Option<String>,
    all_branches: bool,
    first_parent: bool,
    /// Only what changed a file.
    history: Option<FileHistory>,
    entries: Vec<LogEntry>,
    graph: Graph,
    rows: Vec<GraphRow>,
    /// Columns of the widest row so far.
    graph_width: usize,
    complete: bool,
    incoming: Vec<LogEntry>,
    outgoing: Vec<LogEntry>,
    /// Whether "Entrada" and "Saída" show their commits.
    open_traffic: [bool; 2],
    problem: Option<SharedString>,
    /// Reading the references and the first page; a newer reading replaces it.
    loading: Option<Task<()>>,
    paging: Option<Task<()>>,
    search: Entity<InputState>,
    searching: Option<Task<()>>,
    matches: Option<Vec<LogMatch>>,
    matching: HashSet<String>,
    selected: Option<String>,
    /// The commits chosen with `Ctrl`, when there is more than one.
    marked: HashSet<String>,
    /// A commit waiting for the confirmation to go back to it.
    resetting: Option<Commit>,
    details: Option<CommitDetails>,
    reading_details: Option<Task<()>>,
    file: Option<PathBuf>,
    /// Where the user wants the details; `None` leaves it to the width.
    details_below: Option<bool>,
    /// The branches beside the history, when there is room for both.
    show_branches: bool,
    /// The branches in place of the history, when there is not.
    only_branches: bool,
    branch_filter: Entity<InputState>,
    /// Groups of the branch tree that are closed.
    closed_groups: HashSet<SharedString>,
    scroll: UniformListScrollHandle,
    branch_scroll: UniformListScrollHandle,
    /// "Nova branch" while it is open.
    new_branch: Option<(Entity<NewBranchForm>, Subscription)>,
    new_tag: Option<(Entity<new_tag::NewTagForm>, Subscription)>,
    renaming: Option<branch_actions::Renaming>,
    deleting: Option<branch_actions::Deleting>,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<GitEvent> for GitRepositoryPanel {}
impl EventEmitter<PanelEvent> for GitRepositoryPanel {}

impl GitRepositoryPanel {
    pub fn new(git: Entity<GitPanel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            let state = InputState::new(window, cx).placeholder("Buscar mensagem, autor ou hash");
            state.clean_on_escape()
        });
        let branch_filter = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Filtrar branches").clean_on_escape()
        });
        let subscriptions = [
            // The bar shows how many commits there are to send and what is going on.
            cx.observe(&git, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => this.start_search(cx),
                InputEvent::PressEnter { shift, .. } => this.step_match(!shift, cx),
                _ => {}
            }),
            cx.observe(&branch_filter, |_, _, cx| cx.notify()),
        ];
        Self {
            git,
            repository: None,
            state: String::new(),
            references: References::default(),
            labels: HashMap::new(),
            reference: None,
            all_branches: false,
            first_parent: false,
            history: None,
            entries: Vec::new(),
            graph: Graph::default(),
            rows: Vec::new(),
            graph_width: 1,
            complete: false,
            incoming: Vec::new(),
            outgoing: Vec::new(),
            open_traffic: [true; 2],
            problem: None,
            loading: None,
            paging: None,
            search,
            searching: None,
            matches: None,
            matching: HashSet::new(),
            selected: None,
            marked: HashSet::new(),
            resetting: None,
            details: None,
            reading_details: None,
            file: None,
            details_below: None,
            show_branches: true,
            only_branches: false,
            branch_filter,
            closed_groups: HashSet::new(),
            scroll: UniformListScrollHandle::new(),
            branch_scroll: UniformListScrollHandle::new(),
            new_branch: None,
            new_tag: None,
            renaming: None,
            deleting: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn references(&self) -> &References {
        &self.references
    }

    pub fn entries(&self) -> &[LogEntry] {
        &self.entries
    }

    pub fn graph_rows(&self) -> &[GraphRow] {
        &self.rows
    }

    pub fn traffic(&self, which: Traffic) -> &[LogEntry] {
        match which {
            Traffic::Incoming => &self.incoming,
            Traffic::Outgoing => &self.outgoing,
        }
    }

    pub fn details(&self) -> Option<&CommitDetails> {
        self.details.as_ref()
    }

    pub fn matches(&self) -> Option<&[LogMatch]> {
        self.matches.as_deref()
    }

    /// Reads again if `state`, from [`Repository::references_state`], is not the last one.
    pub fn refresh(&mut self, repository: Repository, state: String, cx: &mut Context<Self>) {
        if self.repository.as_ref() == Some(&repository) && self.state == state {
            return;
        }
        self.repository = Some(repository);
        self.state = state;
        self.reload(self.entries.len(), cx);
    }

    fn query(&self) -> LogQuery {
        let scope = match (&self.reference, self.all_branches) {
            (_, true) => LogScope::All,
            (Some(name), _) => LogScope::Reference(name.clone()),
            (None, _) => LogScope::Head,
        };
        let (path, lines) = self.history.clone().map(|it| (it.path, it.lines)).unzip();
        LogQuery { scope, first_parent: self.first_parent, path, lines: lines.flatten() }
    }

    /// Reads the references and the history from the start, up to where it was read before.
    fn reload(&mut self, wanted: usize, cx: &mut Context<Self>) {
        let Some(repository) = self.repository.clone() else { return };
        let mut query = self.query();
        let limit = wanted.max(PAGE);
        self.paging = None;
        let reading = cx.background_spawn(async move {
            let references = repository.references()?;
            if let LogScope::Reference(name) = &query.scope
                && !has(&references, name)
            {
                // The branch was deleted: back to the one in use.
                query.scope = LogScope::Head;
            }
            let entries = match references.head.is_some() {
                true => repository.log_page(&query, 0, limit)?,
                false => Vec::new(),
            };
            let page = Page { complete: entries.len() < limit, entries };
            let traffic = read_traffic(&repository, &references)?;
            Ok::<_, GitError>((references, query.scope, page, traffic))
        });
        self.loading = Some(cx.spawn(async move |this, cx| {
            let read = reading.await;
            this.update(cx, |this, cx| {
                match read {
                    Ok((references, scope, page, (incoming, outgoing))) => {
                        this.problem = None;
                        if scope == LogScope::Head {
                            this.reference = None;
                        }
                        this.labels = labels(&references);
                        this.references = references;
                        this.forget_deleted();
                        (this.incoming, this.outgoing) = (incoming, outgoing);
                        this.start_over();
                        this.add_page(page);
                        this.start_search(cx);
                    }
                    Err(error) => this.problem = Some(error.to_string().into()),
                }
                this.loading = None;
                cx.notify();
            })
            .ok();
        }));
    }

    fn start_over(&mut self) {
        self.entries.clear();
        self.rows.clear();
        self.graph = Graph::default();
        self.graph_width = 1;
        self.complete = false;
    }

    fn add_page(&mut self, page: Page) {
        for entry in &page.entries {
            let parents = match self.first_parent {
                true => entry.parents.get(..1).unwrap_or_default(),
                false => &entry.parents,
            };
            let row = self.graph.push(&entry.commit.hash, parents);
            self.graph_width = self.graph_width.max(row.width());
            self.rows.push(row);
        }
        self.entries.extend(page.entries);
        self.complete = page.complete;
        if self.history.is_some() {
            self.rows = file::single_line(self.entries.len(), self.complete);
            self.graph_width = 1;
        }
    }

    /// Reads up to this commit of the list and a bit more, then does `then`.
    fn load_to(
        &mut self,
        index: usize,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if index < self.entries.len() || self.complete {
            return then(self, cx);
        }
        let Some(repository) = self.repository.clone() else { return };
        let (query, skip) = (self.query(), self.entries.len());
        let limit = (index + 1 - skip).max(PAGE);
        let reading = cx.background_spawn(async move { repository.log_page(&query, skip, limit) });
        self.paging = Some(cx.spawn(async move |this, cx| {
            let read = reading.await;
            this.update(cx, |this, cx| {
                this.paging = None;
                match read {
                    Ok(entries) => {
                        this.add_page(Page { complete: entries.len() < limit, entries });
                        then(this, cx);
                    }
                    Err(error) => this.problem = Some(error.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Another way to look at the history.
    fn change_view(&mut self, cx: &mut Context<Self>) {
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.reload(0, cx);
        cx.notify();
    }

    fn set_all_branches(&mut self, all: bool, cx: &mut Context<Self>) {
        self.all_branches = all;
        self.change_view(cx);
    }

    /// The history of this branch or tag; `None` for what is checked out.
    pub fn show_reference(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        self.only_branches = false;
        self.reference = name;
        self.set_all_branches(false, cx);
    }

    fn start_search(&mut self, cx: &mut Context<Self>) {
        let text = self.search.read(cx).value().trim().to_owned();
        if text.is_empty() {
            self.searching = None;
            self.matches = None;
            self.matching.clear();
            return cx.notify();
        }
        let Some(repository) = self.repository.clone() else { return };
        let query = self.query();
        self.searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            let found = cx.background_spawn(async move { repository.search_log(&query, &text) });
            let found = found.await;
            this.update(cx, |this, cx| {
                this.searching = None;
                match found {
                    Ok(found) => {
                        this.matching = found.iter().map(|it| it.hash.clone()).collect();
                        this.matches = Some(found);
                        let is_match = |hash| this.matching.contains(hash);
                        if !this.selected.as_ref().is_some_and(is_match) {
                            this.go_to_match(0, cx);
                        }
                    }
                    Err(error) => this.problem = Some(error.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Where the selected commit is among the ones found.
    fn current_match(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.matches.as_ref()?.iter().position(|it| it.hash == *selected)
    }

    fn step_match(&mut self, next: bool, cx: &mut Context<Self>) {
        let count = self.matches.as_ref().map_or(0, Vec::len);
        if count == 0 {
            return;
        }
        let to = match (self.current_match(), next) {
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
            (None, _) => 0,
        };
        self.go_to_match(to, cx);
    }

    fn go_to_match(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(found) = self.matches.as_ref().and_then(|found| found.get(at)).cloned() else {
            return;
        };
        self.load_to(found.index, move |this, cx| this.select(found.hash, cx), cx);
    }

    /// Selects a commit and reads its details, without needing it in the list.
    pub fn select(&mut self, hash: String, cx: &mut Context<Self>) {
        if let Some(index) = self.entries.iter().position(|entry| entry.commit.hash == hash) {
            let row = self.head_rows().len() + index;
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        let is_new = self.details.as_ref().is_none_or(|it| it.commit.hash != hash);
        self.selected = Some(hash.clone());
        self.marked.clear();
        cx.notify();
        let Some(repository) = self.repository.clone().filter(|_| is_new) else { return };
        self.file = None;
        let reading = cx.background_spawn(async move { repository.commit_details(&hash) });
        self.reading_details = Some(cx.spawn(async move |this, cx| {
            let read = reading.await;
            this.update(cx, |this, cx| {
                this.reading_details = None;
                match read {
                    Ok(details) => this.details = Some(details),
                    Err(error) => this.problem = Some(error.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Shows the branches, whatever the width, to fill in something above them.
    fn reveal_branches(&mut self) {
        self.show_branches = true;
        self.only_branches = true;
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| search.focus(window, cx));
    }
}

/// The items of a menu, `None` for a line between them.
type MenuItems<A> = Vec<Option<(AppIcon, String, A)>>;

/// A menu whose items do something in the panel.
fn fill_menu<A: Clone + 'static>(
    panel: &GitRepositoryPanel,
    items: MenuItems<A>,
    act: fn(&mut GitRepositoryPanel, &A, &mut Window, &mut Context<GitRepositoryPanel>),
    cx: &mut Context<GitRepositoryPanel>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static + use<A> {
    let this = cx.weak_entity();
    let is_busy = panel.git.read(cx).is_busy();
    move |menu, window, _| {
        // The kit stops at half of the window.
        let menu = menu.max_h(window.viewport_size().height);
        items.iter().fold(menu, |menu, item| match item {
            None => menu.separator(),
            Some((icon, label, action)) => {
                let (this, action) = (this.clone(), action.clone());
                menu.item(
                    PopupMenuItem::new(label.clone())
                        .icon(Icon::new(*icon))
                        .disabled(is_busy)
                        .on_click(move |_, window, cx| {
                            // After the menu gives the focus back.
                            let (this, action) = (this.clone(), action.clone());
                            window.defer(cx, move |window, cx| {
                                this.update(cx, |this, cx| act(this, &action, window, cx)).ok();
                            });
                        }),
                )
            }
        })
    }
}

fn has(references: &References, name: &str) -> bool {
    let local = references.local.iter().map(|it| format!("refs/heads/{}", it.name));
    let remote = references.remote.iter().map(|it| format!("refs/remotes/{}", it.full_name()));
    let tags = references.tags.iter().map(|it| format!("refs/tags/{}", it.name));
    local.chain(remote).chain(tags).any(|it| it == name)
}

fn labels(references: &References) -> HashMap<String, Vec<RefLabel>> {
    let mut labels: HashMap<String, Vec<RefLabel>> = HashMap::new();
    let mut add = |hash: &str, text: String, kind| {
        labels.entry(hash.to_owned()).or_default().push(RefLabel { text: text.into(), kind });
    };
    if references.current().is_none()
        && let Some(head) = &references.head
    {
        add(head, "HEAD".into(), LabelKind::Current);
    }
    let (current, others): (Vec<_>, Vec<_>) =
        references.local.iter().partition(|branch| branch.is_current);
    current.iter().for_each(|it| add(&it.hash, it.name.clone(), LabelKind::Current));
    others.iter().for_each(|it| add(&it.hash, it.name.clone(), LabelKind::Local));
    references.remote.iter().for_each(|it| add(&it.hash, it.full_name(), LabelKind::Remote));
    references.tags.iter().for_each(|it| add(&it.hash, it.name.clone(), LabelKind::Tag));
    labels
}

/// What the current branch has to receive and to send.
fn read_traffic(
    repository: &Repository,
    references: &References,
) -> Result<(Vec<LogEntry>, Vec<LogEntry>), GitError> {
    let Some(branch) = references.current().filter(|branch| !branch.upstream_gone) else {
        return Ok(Default::default());
    };
    let Some(upstream) = branch.upstream.clone() else { return Ok(Default::default()) };
    let between = |from: &str, to: &str, count: usize| match count {
        0 => Ok(Vec::new()),
        _ => {
            let scope = LogScope::Between(from.into(), to.into());
            repository.log_page(&LogQuery { scope, ..LogQuery::default() }, 0, PAGE)
        }
    };
    let upstream = format!("refs/remotes/{upstream}");
    Ok((between("HEAD", &upstream, branch.behind)?, between(&upstream, "HEAD", branch.ahead)?))
}

impl BasePanel for GitRepositoryPanel {
    fn panel_name(&self) -> &'static str {
        "git-repository"
    }

    fn closable(&self, _: &App) -> bool {
        true
    }
}

impl Panel for GitRepositoryPanel {
    /// The name on the document tab bar, which draws its own tabs.
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Repositório Git".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Repositório Git"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for GitRepositoryPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for GitRepositoryPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = cx.processor(|this, size: Size<Pixels>, _, cx| this.render_body(size, cx));
        div()
            .id("git-repository")
            .key_context("GitRepository")
            .on_key_down(cx.listener(Self::on_branch_key))
            .size_full()
            .bg(editor_background(cx))
            .child(container_query(body))
    }
}

impl GitRepositoryPanel {
    fn render_body(
        &mut self,
        size: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let class = WidthClass::of(size.width, cx);
        let below = self.is_below(class);
        // In a low window, the list still has the larger part.
        let height = (size.height / ui_px(1., cx) * 0.45).clamp(80., 230.);
        let has_details = self.details.is_some() || self.reading_details.is_some();
        let list = resizable_panel()
            .size_range(ui_px(100., cx)..Pixels::MAX)
            .child(self.render_history(cx));
        let details = |pane: ResizablePanel, this: &Self, cx: &mut Context<Self>| {
            pane.child(this.render_details(cx))
        };
        let content = match below {
            true => v_resizable("repository-below")
                .child(list)
                .when(has_details, |content| {
                    let pane = pane("git.details-height", height, 80.0..900., cx);
                    content.child(details(pane, self, cx))
                })
                .on_resize(remember([None, Some("git.details-height")])),
            false => h_resizable("repository-beside")
                .child(list)
                .when(has_details, |content| {
                    let pane = pane("git.details-width", 320., 200.0..900., cx);
                    content.child(details(pane, self, cx))
                })
                .on_resize(remember([None, Some("git.details-width")])),
        };
        let content = match (class, self.only_branches) {
            (WidthClass::Compact, true) => self.render_branches(cx).into_any_element(),
            (WidthClass::Compact, false) => content.into_any_element(),
            _ if !self.show_branches => content.into_any_element(),
            _ => {
                let branches = pane("git.branches", 230., 140.0..600., cx);
                h_resizable("repository-branches")
                    .child(branches.child(self.render_branches(cx)))
                    .child(resizable_panel().child(content))
                    .on_resize(remember([Some("git.branches"), None]))
                    .into_any_element()
            }
        };
        v_flex()
            .size_full()
            .overflow_hidden()
            .child(self.render_bar(class, cx))
            .children(self.render_file_bar(cx))
            .children(self.render_resetting(cx))
            .children(self.problem.clone().map(|problem| {
                div().flex_none().px_3().py_1().text_color(cx.theme().danger).child(problem)
            }))
            .child(div().flex_1().min_h_0().child(content))
    }

    /// Whether the details go below the history.
    fn is_below(&self, class: WidthClass) -> bool {
        class == WidthClass::Compact || self.details_below.unwrap_or(class == WidthClass::Medium)
    }
}
