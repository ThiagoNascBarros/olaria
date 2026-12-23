//! The open pull requests of the repository.

use std::ops::Range;

use gpui_kit::{
    component::{
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
    },
    prelude::FluentBuilder as _,
    uniform_list,
};

use super::*;
use crate::theme::{accents, ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    Mine,
    Assigned,
    All,
}

impl Filter {
    const EVERY: [Self; 3] = [Self::All, Self::Mine, Self::Assigned];

    fn label(self) -> &'static str {
        match self {
            Self::Mine => "Minhas",
            Self::Assigned => "Atribuídas a mim",
            Self::All => "Todas abertas",
        }
    }

    fn accepts(self, pull: &Pull, login: &str) -> bool {
        let is_me = |name: &String| name.eq_ignore_ascii_case(login);
        match self {
            Self::Mine => is_me(&pull.author),
            Self::Assigned => pull.assignees.iter().any(is_me),
            Self::All => true,
        }
    }
}

impl PullsPanel {
    pub(super) fn load_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(
            window,
            cx,
            |github, place| github.pulls(&place.slug),
            |this, pulls, _, _| this.pulls = pulls,
        );
    }

    /// The pull requests that the filter lets through.
    pub fn shown(&self) -> Vec<&Pull> {
        let login = self.account.as_ref().map_or("", |it| it.login.as_str());
        self.pulls.iter().filter(|pull| self.filter.accepts(pull, login)).collect()
    }

    pub(super) fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let shown: Vec<Pull> = self.shown().into_iter().cloned().collect();
        let (this, current) = (cx.weak_entity(), self.filter);
        let filter = Button::new("pulls-filter")
            .outline()
            .small()
            .label(current.label())
            .accessibility_label("Pull requests exibidas")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                Filter::EVERY.into_iter().fold(menu, |menu, filter| {
                    let this = this.clone();
                    let item = PopupMenuItem::new(filter.label()).checked(filter == current);
                    menu.item(item.on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            this.filter = filter;
                            cx.notify();
                        })
                        .ok();
                    }))
                })
            });
        let refresh = Button::new("refresh-pulls")
            .ghost()
            .small()
            .icon(Icon::new(AppIcon::Refresh))
            .tooltip("Atualizar")
            .accessibility_label("Atualizar pull requests")
            .loading(self.is_working())
            .on_click(cx.listener(|this, _, window, cx| this.go(PullsPage::List, window, cx)));
        let new = Button::new("new-pull")
            .ghost()
            .small()
            .icon(Icon::new(AppIcon::Add))
            .label("Criar pull request")
            .on_click(cx.listener(|this, _, window, cx| this.go(PullsPage::New, window, cx)));
        let login = self.account.as_ref().map(|it| it.login.clone()).unwrap_or_default();
        let account = Button::new("pulls-account")
            .ghost()
            .small()
            .label(login)
            .tooltip("Conta do GitHub")
            .accessibility_label("Conta do GitHub")
            .on_click(cx.listener(|this, _, window, cx| this.go(PullsPage::Account, window, cx)));
        let slug = self.place.as_ref().map(|it| it.slug.to_string()).unwrap_or_default();
        let muted = cx.theme().muted_foreground;
        let bar = Self::bar(cx)
            .child(filter)
            .child(refresh)
            .child(new)
            .child(div().flex_1())
            .child(div().text_color(muted).child(slug))
            .child(account);
        let empty = shown.is_empty().then(|| {
            div().p_3().text_color(muted).child(match self.is_working() {
                true => "Lendo as pull requests...",
                false => "Nenhuma pull request aberta aqui.",
            })
        });
        let rows = uniform_list(
            "pulls",
            shown.len(),
            cx.processor(move |_, range: Range<usize>, _, cx| {
                let rows = shown.get(range).unwrap_or_default().iter();
                rows.map(|pull| Self::render_row(pull, cx)).collect::<Vec<_>>()
            }),
        );
        let rows = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(rows.track_scroll(&self.scroll).size_full())
            .vertical_scrollbar(&self.scroll);
        v_flex().size_full().child(bar).children(empty).child(rows).into_any_element()
    }

    fn render_row(pull: &Pull, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let small = |width: f32, text: String| {
            div().flex_none().w(ui(width)).truncate().text_xs().text_color(muted).child(text)
        };
        let number = pull.number;
        let icon = Icon::new(AppIcon::BranchRequest).small().flex_none();
        h_flex()
            .id(("pull-row", number as usize))
            .aria_label(format!("Pull request {number}: {}", pull.title))
            .w_full()
            .h(ui(28.))
            .px_3()
            .gap_2()
            .hover(|it| it.bg(cx.theme().list_hover))
            .child(icon.text_color(if pull.draft { muted } else { accents(cx).clay }))
            .child(small(44., format!("#{number}")))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(div().min_w_0().truncate().child(pull.title.clone()))
                    .when(pull.draft, |it| {
                        it.child(div().text_xs().text_color(muted).child("Rascunho"))
                    }),
            )
            .child(small(240., format!("{} → {}", pull.head, pull.base)))
            .child(small(120., pull.author.clone()))
            .child(small(110., time_text(pull.updated)))
            .on_click(cx.listener(move |this, _, window, cx| this.show_pull(number, window, cx)))
            .test_support()
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_by_who_wrote_and_who_answers_for_it() {
        let pull = |author: &str, assignees: &[&str]| Pull {
            number: 1,
            title: String::new(),
            author: author.into(),
            assignees: assignees.iter().map(|it| (*it).to_owned()).collect(),
            draft: false,
            head: String::new(),
            head_commit: String::new(),
            is_from_fork: false,
            base: String::new(),
            is_open: true,
            merged: false,
            updated: Timestamp::UNIX_EPOCH,
            address: String::new(),
            body: String::new(),
        };
        let accepts = |pull: &Pull| Filter::EVERY.map(|filter| filter.accepts(pull, "ana"));
        assert_eq!(accepts(&pull("Ana", &["bia"])), [true, true, false]);
        assert_eq!(accepts(&pull("bia", &["bia", "ana"])), [true, false, true]);
    }
}
