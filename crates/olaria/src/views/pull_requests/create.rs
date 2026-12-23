//! Creating a pull request from the current branch.

use gpui_kit::{
    component::{
        Selectable as _,
        checkbox::Checkbox,
        input::{Input, Textarea, TextareaState},
        menu::{DropdownMenu as _, PopupMenuItem},
        text::TextView,
    },
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::{
    hosting::github::NewPull,
    vcs::git::{Commit, LogQuery, LogScope, Range, RangeFiles, Status},
};

use super::*;
use crate::{theme::ui, views::editor::change_color};

/// How many commits are listed at most.
const COMMITS: usize = 100;

/// What of the repository a new pull request depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Source {
    branch: String,
    /// Its name on the server; `None` while it was not sent.
    sent: Option<String>,
    /// Commits the server does not have.
    ahead: usize,
}

impl Source {
    fn of(status: &Status, remote: &str) -> Option<Self> {
        let upstream = status.upstream.as_deref();
        let sent = upstream.and_then(|it| it.strip_prefix(remote)?.strip_prefix('/'));
        Some(Self {
            branch: status.branch.clone()?,
            sent: sent.map(str::to_owned),
            ahead: status.ahead,
        })
    }
}

/// What goes in, from what is on this computer.
type Brings = Result<(Vec<Commit>, RangeFiles), SharedString>;

pub(super) struct NewForm {
    source: Source,
    base: Option<String>,
    bases: Vec<String>,
    /// There is one already for this branch.
    existing: Option<Pull>,
    brings: Option<Brings>,
    title: Entity<InputState>,
    /// The title Olaria wrote, which changes with the branch while nobody edits it.
    suggested: String,
    body: Entity<TextareaState>,
    has_preview: bool,
    draft: bool,
}

/// The branches of a server that can receive the changes.
fn bases(repository: &Repository, remote: &str) -> Vec<String> {
    let found = repository.references().map(|it| it.remote).unwrap_or_default();
    found.into_iter().filter(|it| it.remote == remote).map(|it| it.name).collect()
}

fn brings(repository: &Repository, base: &str, branch: &str) -> Brings {
    let range = Range { from: base.to_owned(), to: Some(branch.to_owned()), since_base: true };
    let files = repository.range_files(&range).map_err(|it| it.to_string())?;
    let scope = LogScope::Between(base.to_owned(), branch.to_owned());
    let query = LogQuery { scope, ..LogQuery::default() };
    let commits = repository.log_page(&query, 0, COMMITS).map_err(|it| it.to_string())?;
    Ok((commits.into_iter().map(|it| it.commit).collect(), files))
}

impl PullsPanel {
    fn source(&self, cx: &App) -> Option<Source> {
        let remote = &self.place.as_ref()?.remote;
        Source::of(self.git.read(cx).status()?, remote)
    }

    /// The page follows the branch that is checked out and what was sent of it.
    pub(super) fn follow_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_old =
            self.new.as_ref().is_some_and(|new| Some(&new.source) != self.source(cx).as_ref());
        if self.page == PullsPage::New && is_old && !self.is_working() {
            self.start_new(window, cx);
        }
    }

    /// Suggests a pull request in the Git panel, unless the branch already has one.
    pub fn offer(
        &mut self,
        remote: String,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = self.place.clone().filter(|place| place.remote == remote);
        let (Some(account), Some(place)) = (&self.account, place) else { return };
        let (github, name) = (account.github.clone(), branch.clone());
        let looking = cx.background_spawn(async move { github.pull_of(&place.slug, &name) });
        cx.spawn_in(window, async move |this, cx| {
            // Without an answer, it is still up to the user.
            if !matches!(looking.await, Ok(Some(_))) {
                this.update(cx, |this, cx| {
                    this.git.update(cx, |git, cx| git.offer_pull(branch, cx));
                })
                .ok();
            }
        })
        .detach();
    }

    pub(super) fn start_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.source(cx) else {
            self.new = None;
            return;
        };
        let (branch, sent) = (source.branch.clone(), source.sent.clone());
        match &mut self.new {
            Some(new) if new.source.branch == source.branch => new.source = source,
            _ => {
                let title = cx.new(|cx| InputState::new(window, cx).placeholder("Título"));
                let body = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(6, 16)
                        .placeholder("Descrição, em Markdown")
                });
                self.new = Some(NewForm {
                    source,
                    base: None,
                    bases: Vec::new(),
                    existing: None,
                    brings: None,
                    title,
                    suggested: String::new(),
                    body,
                    has_preview: false,
                    draft: false,
                });
            }
        }
        let chosen = self.new.as_ref().and_then(|new| new.base.clone());
        self.ask(
            window,
            cx,
            move |github, place| {
                let base = match chosen {
                    Some(base) => base,
                    None => github.default_branch(&place.slug)?,
                };
                let existing = match &sent {
                    Some(head) => github.pull_of(&place.slug, head)?,
                    None => None,
                };
                let bases = bases(&place.repository, &place.remote);
                let there = format!("{}/{base}", place.remote);
                let brings = brings(&place.repository, &there, &branch);
                Ok((base, bases, existing, brings))
            },
            |this, (base, bases, existing, brings), window, cx| {
                let Some(new) = &mut this.new else { return };
                let last = brings.as_ref().ok().and_then(|(commits, _)| commits.first());
                let subject = last.map(|it| it.subject.clone()).unwrap_or_default();
                if new.title.read(cx).value() == new.suggested {
                    new.title.update(cx, |it, cx| it.set_value(subject.clone(), window, cx));
                    new.suggested = subject;
                }
                (new.base, new.bases, new.existing) = (Some(base), bases, existing);
                new.brings = Some(brings);
            },
        );
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(NewForm { source, base: Some(base), title, body, draft, .. }) = &self.new else {
            return;
        };
        let Some(head) = source.sent.clone() else { return };
        let title = title.read(cx).value().trim().to_owned();
        if title.is_empty() || self.is_working() {
            return;
        }
        let body = body.read(cx).value().to_string();
        let new = NewPull { title, body, head, base: base.clone(), draft: *draft };
        self.ask(
            window,
            cx,
            move |github, place| github.create_pull(&place.slug, &new),
            |this, pull, window, cx| {
                this.new = None;
                this.show_pull(pull.number, window, cx);
            },
        );
    }

    pub(super) fn render_new(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let bar = Self::bar(cx)
            .child(Self::back_button(cx))
            .child(div().font_semibold().child("Criar pull request"));
        let page = v_flex().size_full().child(bar);
        let Some(new) = &self.new else {
            let text = "Escolha uma branch antes de criar uma pull request.";
            return page.child(div().p_3().text_color(muted).child(text)).into_any_element();
        };
        let form = v_flex().p_3().gap_3().max_w(ui(860.)).child(self.render_branches(new, cx));
        let form = match (&new.existing, &new.source) {
            (Some(pull), _) => form.child(Self::render_existing(pull, cx)),
            (None, Source { sent: None, .. }) => form.child(self.render_unsent(
                "Esta branch ainda não foi enviada ao GitHub.",
                "Enviar a branch",
                cx,
            )),
            (None, Source { ahead: 1.., .. }) => form.child(self.render_unsent(
                "Há commits que ainda não foram enviados: eles não entram na pull request.",
                "Enviar os commits",
                cx,
            )),
            _ => form,
        };
        let form = form.when(new.existing.is_none(), |form| {
            form.child(Input::new(&new.title).id("pull-title-field").small().aria_label("Título"))
                .child(self.render_body(new, cx))
                .child(self.render_create(new, cx))
        });
        let form = form.child(Self::render_brings(new, cx));
        page.child(div().id("new-pull-page").flex_1().min_h_0().overflow_y_scroll().child(form))
            .into_any_element()
    }

    fn render_branches(&self, new: &NewForm, cx: &mut Context<Self>) -> AnyElement {
        let base = new.base.clone().unwrap_or_else(|| "...".into());
        let (this, bases, current) = (cx.weak_entity(), new.bases.clone(), new.base.clone());
        let choice = Button::new("pull-base")
            .outline()
            .small()
            .label(base.clone())
            .accessibility_label(format!("Branch de destino: {base}"))
            .dropdown_caret(true)
            .disabled(self.is_working())
            .dropdown_menu(move |menu, _, _| {
                bases.iter().fold(menu.max_h(px(320.)).scrollable(true), |menu, name| {
                    let (this, chosen) = (this.clone(), name.clone());
                    let item =
                        PopupMenuItem::new(name.clone()).checked(current.as_ref() == Some(name));
                    menu.item(item.on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| {
                            if let Some(new) = &mut this.new {
                                new.base = Some(chosen.clone());
                            }
                            this.start_new(window, cx);
                        })
                        .ok();
                    }))
                })
            });
        h_flex()
            .gap_2()
            .child("De")
            .child(div().font_semibold().child(new.source.branch.clone()))
            .child("para")
            .child(choice)
            .into_any_element()
    }

    fn render_existing(pull: &Pull, cx: &mut Context<Self>) -> AnyElement {
        let number = pull.number;
        let text = format!("Esta branch já tem a pull request #{number}: {}", pull.title);
        h_flex()
            .gap_2()
            .child(div().id("existing-pull").aria_label(text.clone()).child(text).test_support())
            .child(Button::new("show-existing").primary().xsmall().label("Ver").on_click(
                cx.listener(move |this, _, window, cx| this.show_pull(number, window, cx)),
            ))
            .into_any_element()
    }

    fn render_unsent(
        &self,
        text: &'static str,
        action: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon = Icon::new(AppIcon::Warning).small().text_color(cx.theme().warning);
        let send = Button::new("send-branch")
            .outline()
            .xsmall()
            .label(action)
            .disabled(self.git.read(cx).is_busy())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(GitEvent::Push)));
        h_flex()
            .gap_2()
            .child(icon)
            .child(div().id("unsent-branch").aria_label(text).child(text).test_support())
            .child(send)
            .into_any_element()
    }

    fn render_body(&self, new: &NewForm, cx: &mut Context<Self>) -> AnyElement {
        let choose = |id: &'static str, label: &'static str, preview: bool| {
            let button = Button::new(id).ghost().xsmall().label(label);
            button.selected(new.has_preview == preview).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(new) = &mut this.new {
                        new.has_preview = preview;
                        cx.notify();
                    }
                },
            ))
        };
        let tabs = h_flex().gap_1().child(choose("write-body", "Escrever", false)).child(choose(
            "preview-body",
            "Prévia",
            true,
        ));
        let content = match new.has_preview {
            false => Textarea::new(&new.body).aria_label("Descrição").into_any_element(),
            true => div()
                .min_h(ui(120.))
                .p_2()
                .border_1()
                .border_color(cx.theme().border)
                .rounded(px(4.))
                .child(TextView::markdown("body-preview", new.body.read(cx).value().to_string()))
                .into_any_element(),
        };
        v_flex().gap_1().child(tabs).child(content).into_any_element()
    }

    fn render_create(&self, new: &NewForm, cx: &mut Context<Self>) -> AnyElement {
        let has_title = !new.title.read(cx).value().trim().is_empty();
        let brings_nothing = matches!(&new.brings, Some(Ok((commits, _))) if commits.is_empty());
        let is_ready =
            has_title && !brings_nothing && new.source.sent.is_some() && new.base.is_some();
        let create = Button::new("create-pull")
            .primary()
            .small()
            .label("Criar")
            .accessibility_label("Criar a pull request")
            .disabled(!is_ready)
            .loading(self.is_working())
            .on_click(cx.listener(|this, _, window, cx| this.create(window, cx)));
        let draft = Checkbox::new("pull-draft").label("Rascunho").checked(new.draft).on_click(
            cx.listener(|this, checked: &bool, _, cx| {
                if let Some(new) = &mut this.new {
                    new.draft = *checked;
                    cx.notify();
                }
            }),
        );
        h_flex().gap_3().child(create).child(draft).into_any_element()
    }

    /// The commits and the files that go in.
    fn render_brings(new: &NewForm, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let (commits, files) = match &new.brings {
            None => {
                return div().text_color(muted).child("Lendo o que entra...").into_any_element();
            }
            Some(Err(problem)) => {
                return div()
                    .text_color(cx.theme().danger)
                    .child(problem.clone())
                    .into_any_element();
            }
            Some(Ok((commits, files))) => (commits, &files.files),
        };
        if commits.is_empty() {
            let text = "Esta branch não traz nenhum commit para o destino.";
            return div().text_color(muted).child(text).into_any_element();
        }
        let title = |text: String| div().font_semibold().child(text);
        let commit_rows = commits.iter().map(|commit| {
            let hash = commit.short_hash().to_owned();
            let hash = div().flex_none().text_xs().text_color(muted).child(hash);
            h_flex().gap_2().child(hash).child(div().truncate().child(commit.subject.clone()))
        });
        let file_rows = files.iter().map(|file| {
            let letter = div().flex_none().w(ui(12.)).text_color(change_color(file.kind, cx));
            let path = file.path.display().to_string();
            h_flex()
                .gap_2()
                .child(letter.child(file.kind.letter()))
                .child(div().truncate().child(path))
        });
        let more = if commits.len() == COMMITS { "+" } else { "" };
        v_flex()
            .gap_1()
            .child(title(format!("Commits ({}{more})", commits.len())))
            .children(commit_rows)
            .child(title(format!("Arquivos ({})", files.len())).pt_2())
            .children(file_rows)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_is_sent_only_when_it_follows_one_of_the_same_server() {
        let mut status = Status { branch: Some("frete".into()), ahead: 2, ..Status::default() };
        let sent = |status: &Status| Source::of(status, "origin").unwrap().sent;
        assert_eq!(sent(&status), None);
        status.upstream = Some("copia/frete".into());
        assert_eq!(sent(&status), None);
        status.upstream = Some("origin/feature/frete".into());
        assert_eq!(sent(&status).as_deref(), Some("feature/frete"));
        status.branch = None;
        assert_eq!(Source::of(&status, "origin"), None);
    }
}
