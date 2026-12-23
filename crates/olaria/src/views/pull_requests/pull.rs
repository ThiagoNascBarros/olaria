//! One pull request: what it is for, the conversation, the files, and what to do with it.

use std::path::PathBuf;

use gpui_kit::{
    ClickEvent, Hsla,
    component::{
        diff::DiffState,
        input::{Textarea, TextareaState},
        resizable::{h_resizable, resizable_panel},
        tag::Tag,
    },
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::hosting::github::{EventKind, FileChange, PullDetails, Thread};

use super::*;
use crate::{
    theme::ui,
    views::{
        arrangement::{pane, remember},
        editor::change_color,
    },
};

/// What the right side shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Shown {
    Conversation,
    File(PathBuf),
}

pub(super) struct OpenPull {
    pub number: u64,
    pub details: Option<PullDetails>,
    pub shown: Shown,
    pub diff: Entity<DiffState>,
    /// The next comment of the conversation.
    comment: Entity<TextareaState>,
    pub writing: Option<review::Writing>,
}

fn state_text(pull: &Pull) -> &'static str {
    match pull {
        Pull { merged: true, .. } => "Mesclada",
        Pull { is_open: false, .. } => "Fechada",
        Pull { draft: true, .. } => "Rascunho",
        _ => "Aberta",
    }
}

fn event_text(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Commented => "comentou",
        EventKind::Approved => "aprovou",
        EventKind::ChangesRequested => "pediu mudanças",
    }
}

impl PullsPanel {
    pub fn show_pull(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.as_ref().is_none_or(|open| open.number != number) {
            let comment = cx.new(|cx| {
                TextareaState::new(window, cx).auto_grow(3, 10).placeholder("Escreva um comentário")
            });
            self.open = Some(OpenPull {
                number,
                details: None,
                shown: Shown::Conversation,
                diff: review::empty_diff(cx),
                comment,
                writing: None,
            });
        }
        self.go(PullsPage::Pull, window, cx);
    }

    pub fn details(&self) -> Option<&PullDetails> {
        self.open.as_ref()?.details.as_ref()
    }

    pub(super) fn load_pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(number) = self.open.as_ref().map(|open| open.number) else { return };
        self.ask(
            window,
            cx,
            move |github, place| github.pull(&place.slug, number),
            |this, details, _, cx| this.set_details(details, cx),
        );
    }

    fn set_details(&mut self, details: PullDetails, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_mut().filter(|it| it.number == details.pull.number) else {
            return;
        };
        let before = open.details.replace(details);
        let shown = open.shown.clone();
        let file = |details: &PullDetails| match &shown {
            Shown::File(path) => details.files.iter().find(|it| it.path == *path).cloned(),
            Shown::Conversation => None,
        };
        let (old, new) = (before.as_ref().and_then(&file), open.details.as_ref().and_then(&file));
        // The same differences stay where they were scrolled to.
        if new.is_none() {
            open.shown = Shown::Conversation;
        } else if old != new
            && let Shown::File(path) = shown
        {
            self.show_file(path, cx);
        }
        cx.notify();
    }

    /// Does something on GitHub and reads the pull request again.
    pub(super) fn change_pull(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&GitHub, &Slug, &Pull) -> Result<(), GitHubError> + Send + 'static,
        then: impl FnOnce(&mut OpenPull, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(pull) = self.details().map(|it| it.pull.clone()) else { return };
        if self.is_working() {
            return;
        }
        let number = pull.number;
        self.ask(
            window,
            cx,
            move |github, place| work(github, &place.slug, &pull),
            move |this, (), window, cx| {
                // Only what was sent leaves the field.
                if let Some(open) = this.open.as_mut().filter(|it| it.number == number) {
                    then(open, window, cx);
                }
                this.load_pull(window, cx);
            },
        );
    }

    fn send_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let text = open.comment.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let number = open.number;
        self.change_pull(
            window,
            cx,
            move |github, slug, _| github.comment(slug, number, &text),
            |open, window, cx| {
                open.comment.update(cx, |field, cx| field.set_value("", window, cx));
            },
        );
    }

    fn checkout(&mut self, cx: &mut Context<Self>) {
        let (Some(details), Some(place)) = (self.details(), &self.place) else { return };
        let pull = &details.pull;
        cx.emit(GitEvent::CheckoutPull {
            remote: place.remote.clone(),
            number: pull.number,
            branch: (!pull.is_from_fork).then(|| pull.head.clone()),
        });
    }

    pub(super) fn render_pull(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(open) = &self.open else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let bar = Self::bar(cx).child(Self::back_button(cx));
        let Some(details) = &open.details else {
            let text = if self.is_working() { "Lendo a pull request..." } else { "" };
            let bar = bar.child(format!("#{}", open.number));
            let text = div().p_3().text_color(muted).child(text);
            return v_flex().size_full().child(bar).child(text).into_any_element();
        };
        let pull = &details.pull;
        let title = format!("#{} {}", pull.number, pull.title);
        let is_busy = self.git.read(cx).is_busy();
        let branches = format!("{} → {}", pull.head, pull.base);
        let bar = bar
            .child(
                div()
                    .id("pull-title")
                    .aria_label(title.clone())
                    .min_w_0()
                    .truncate()
                    .font_semibold()
                    .child(title)
                    .test_support(),
            )
            .child(Tag::secondary().outline().xsmall().child(state_text(pull)))
            .child(div().flex_1().min_w_0().truncate().text_xs().text_color(muted).child(branches))
            .child(
                Button::new("refresh-pull")
                    .ghost()
                    .small()
                    .icon(Icon::new(AppIcon::Refresh))
                    .tooltip("Atualizar")
                    .accessibility_label("Atualizar pull request")
                    .loading(self.is_working())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.go(PullsPage::Pull, window, cx);
                    })),
            )
            .child(
                Button::new("checkout-pull")
                    .outline()
                    .small()
                    .icon(Icon::new(AppIcon::Branch))
                    .label("Fazer checkout da branch")
                    .disabled(is_busy)
                    .on_click(cx.listener(|this, _, _, cx| this.checkout(cx))),
            )
            .child(Self::link_button("open-pull", "Abrir no GitHub", pull.address.clone()));
        let page = match &open.shown {
            Shown::Conversation => self.render_conversation(open, details, cx),
            Shown::File(path) => self.render_review(open, details, path, cx),
        };
        let files = pane("pull.files", 280., 160.0..600., cx);
        let body = div().flex_1().min_h_0().child(
            h_resizable("pull-panes")
                .child(files.child(self.render_files(open, details, cx)))
                .child(resizable_panel().child(div().size_full().child(page)))
                .on_resize(remember([Some("pull.files"), None])),
        );
        v_flex().size_full().child(bar).child(body).into_any_element()
    }

    /// The list on the left: the conversation and each file.
    fn render_files(
        &self,
        open: &OpenPull,
        details: &PullDetails,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = |id: (&'static str, usize), is_selected: bool| {
            let row = h_flex().id(id).w_full().flex_none().h(ui(26.)).px_2().gap_2();
            row.when(is_selected, |row| row.bg(cx.theme().list_active))
                .when(!is_selected, |row| row.hover(|it| it.bg(cx.theme().list_hover)))
        };
        let conversation = row(("conversation", 0), open.shown == Shown::Conversation)
            .aria_label("Conversa")
            .child(Icon::new(AppIcon::Comment).small())
            .child("Conversa")
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(open) = &mut this.open {
                    open.shown = Shown::Conversation;
                    cx.notify();
                }
            }))
            .test_support()
            .into_any_element();
        let muted = cx.theme().muted_foreground;
        let title = format!("Arquivos ({})", details.files.len());
        let title = div().px_2().pt_2().pb_1().text_xs().text_color(muted).child(title);
        let files = details.files.iter().enumerate().map(|(index, file)| {
            let name = file.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let is_shown = matches!(&open.shown, Shown::File(path) if *path == file.path);
            let comments = details.threads.iter().filter(|it| it.path == file.path);
            let comments: usize = comments.map(|it| it.comments.len()).sum();
            let label = match comments {
                0 => format!("Arquivo {name}"),
                1 => format!("Arquivo {name}, 1 comentário"),
                many => format!("Arquivo {name}, {many} comentários"),
            };
            let path = file.path.clone();
            let whole = file.path.display().to_string();
            row(("pull-file", index), is_shown)
                .aria_label(label)
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(whole.clone()).build(window, cx)
                })
                .child(
                    div()
                        .flex_none()
                        .w(ui(12.))
                        .font_semibold()
                        .text_color(change_color(file.kind, cx))
                        .child(file.kind.letter()),
                )
                .child(div().flex_1().min_w_0().truncate().child(name))
                .children((comments > 0).then(|| {
                    let icon = Icon::new(AppIcon::Comment).xsmall();
                    h_flex().flex_none().gap_1().text_xs().child(icon).child(comments.to_string())
                }))
                .child(render_counts(file, cx))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.show_file(path.clone(), cx);
                }))
                .test_support()
                .into_any_element()
        });
        let files: Vec<_> = files.collect();
        v_flex()
            .id("pull-files")
            .size_full()
            .overflow_y_scroll()
            .child(conversation)
            .child(title)
            .children(files)
            .into_any_element()
    }

    fn render_conversation(
        &self,
        open: &OpenPull,
        details: &PullDetails,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pull = &details.pull;
        let border = cx.theme().border;
        let card = |content: gpui_kit::Div| {
            content.flex_none().p_3().border_1().border_color(border).rounded(px(4.))
        };
        let body = match pull.body.trim() {
            "" => "*Sem descrição.*".to_owned(),
            body => body.to_owned(),
        };
        let description = card(said("pull-body", pull.author.clone(), body, cx));
        let events = details.events.iter().enumerate().map(|(index, event)| {
            let what = event_text(event.kind);
            let title = format!("{} {what} em {}", event.author, time_text(event.time));
            card(said(("pull-event", index), title, event.body.clone(), cx))
        });
        let events: Vec<_> = events.collect();
        // What is about lines that are not there any more has no place in the differences.
        let lost = details.threads.iter().filter(|it| it.place.is_none()).map(|thread| {
            let title = format!("{}, em uma versão anterior", thread.path.display());
            card(self.render_thread(open, thread, cx))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(title))
        });
        let cards: Vec<_> = std::iter::once(description).chain(events).chain(lost).collect();
        let is_empty = open.comment.read(cx).value().trim().is_empty();
        let send = Button::new("send-comment")
            .primary()
            .small()
            .label("Comentar")
            .disabled(is_empty || self.is_working())
            .on_click(cx.listener(|this, _, window, cx| this.send_comment(window, cx)));
        let field = Textarea::new(&open.comment).aria_label("Comentário");
        v_flex()
            .id("pull-conversation")
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .gap_3()
            .children(cards)
            .child(v_flex().flex_none().gap_2().child(field).child(h_flex().child(send)))
            .into_any_element()
    }

    /// A conversation about a line, with the field to answer it.
    pub(super) fn render_thread(
        &self,
        open: &OpenPull,
        thread: &Thread,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        review::ThreadView::new(self, open, cx).render(thread, cx)
    }
}

pub(super) fn render_counts(file: &FileChange, cx: &App) -> impl IntoElement + use<> {
    let count = |sign: char, count: usize, color: Hsla| {
        (count > 0).then(|| div().text_color(color).child(format!("{sign}{count}")))
    };
    h_flex()
        .flex_none()
        .gap_1()
        .text_xs()
        .children(count('+', file.additions, cx.theme().success))
        .children(count('−', file.deletions, cx.theme().danger))
}
