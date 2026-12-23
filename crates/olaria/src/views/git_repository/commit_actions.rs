//! What can be done with a commit of the list (OLARIA-062): the menu, choosing more than one and
//! the confirmation to go back to it, without another window.

use gpui_kit::{
    ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::PopupMenu,
    },
    div,
};
use olaria_core::vcs::git::{Commit, Range, ResetMode};

use super::{GitEvent, GitRepositoryPanel, MenuItems, fill_menu};
use crate::{assets::AppIcon, views::editor::DiffSource};

/// What an item of the menu does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CommitAction {
    Emit(GitEvent),
    NewBranch(String),
    NewTag(Commit),
    /// Asks before losing the changes.
    ResetHard(Commit),
    Previous(Commit),
    CopyId(String),
}

/// The items for some commits, the oldest first.
fn actions(commits: &[Commit]) -> MenuItems<CommitAction> {
    use CommitAction::{CopyId, Emit, NewBranch, NewTag, Previous, ResetHard};
    let hashes = || commits.iter().map(|it| it.hash.clone()).collect();
    let pick =
        |label: String| Some((AppIcon::BranchRequest, label, Emit(GitEvent::CherryPick(hashes()))));
    let compare = |from: &Commit, to: Option<&Commit>| {
        let to = to.map(|it| it.hash.clone());
        Emit(GitEvent::Compare(Range { from: from.hash.clone(), to, since_base: false }))
    };
    match commits {
        [] => Vec::new(),
        [commit] => {
            let hash = commit.hash.clone();
            let mixed = GitEvent::Reset { commit: hash.clone(), mode: ResetMode::Mixed };
            let item = |icon, label: &str, action| Some((icon, label.to_owned(), action));
            vec![
                item(AppIcon::Branch, "Nova branch...", NewBranch(hash.clone())),
                item(AppIcon::TagAdd, "Nova marca...", NewTag(commit.clone())),
                None,
                pick("Cherry-pick".into()),
                item(AppIcon::Undo, "Reverter", Emit(GitEvent::Revert(hash.clone()))),
                item(AppIcon::Reset, "Redefinir e manter alterações (--mixed)", Emit(mixed)),
                item(
                    AppIcon::Reset,
                    "Redefinir e excluir alterações (--hard)",
                    ResetHard(commit.clone()),
                ),
                None,
                item(AppIcon::Compare, "Comparar com anterior", Previous(commit.clone())),
                item(AppIcon::BranchCompare, "Comparar com local", compare(commit, None)),
                item(AppIcon::Copy, "Copiar ID do commit", CopyId(hash)),
            ]
        }
        [first, .., last] => {
            let mut items = vec![pick(format!("Cherry-pick de {} commits", commits.len()))];
            if commits.len() == 2 {
                let compare = compare(first, Some(last));
                items.push(Some((AppIcon::BranchCompare, "Comparar commits".into(), compare)));
            }
            items
        }
    }
}

impl GitRepositoryPanel {
    /// With `Ctrl`, adds a commit to the chosen ones or takes it out.
    pub(super) fn toggle_mark(&mut self, hash: &str, cx: &mut Context<Self>) {
        let mut marked = std::mem::take(&mut self.marked);
        if marked.is_empty() {
            marked.extend(self.selected.clone());
        }
        if !marked.remove(hash) {
            marked.insert(hash.to_owned());
            self.select(hash.to_owned(), cx);
        }
        self.marked = marked;
        cx.notify();
    }

    pub(super) fn is_chosen(&self, hash: &str) -> bool {
        match self.marked.is_empty() {
            true => self.selected.as_deref() == Some(hash),
            false => self.marked.contains(hash),
        }
    }

    /// The commits the menu of this one is about, the oldest first.
    fn chosen(&self, commit: &Commit) -> Vec<Commit> {
        if self.marked.len() < 2 || !self.marked.contains(&commit.hash) {
            return vec![commit.clone()];
        }
        let mut left = self.marked.clone();
        let listed = self.incoming.iter().chain(&self.outgoing).chain(&self.entries);
        let listed = listed.map(|entry| &entry.commit).filter(|it| left.remove(&it.hash));
        let mut chosen: Vec<_> = listed.cloned().collect();
        chosen.reverse();
        chosen
    }

    pub(super) fn commit_menu(
        &self,
        commit: &Commit,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static + use<>
    {
        fill_menu(self, actions(&self.chosen(commit)), Self::act_on_commit, cx)
    }

    fn act_on_commit(
        &mut self,
        action: &CommitAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action.clone() {
            CommitAction::Emit(event) => {
                self.resetting = None;
                cx.emit(event);
            }
            CommitAction::NewBranch(hash) => self.start_branch(Some(hash), window, cx),
            CommitAction::NewTag(commit) => self.start_tag(commit, window, cx),
            CommitAction::ResetHard(commit) => self.resetting = Some(commit),
            CommitAction::Previous(commit) => {
                self.select(commit.hash.clone(), cx);
                match self.history.is_some() {
                    true => self.compare_with_previous(cx),
                    false => cx.emit(GitEvent::ShowDiff(DiffSource::Commit(commit))),
                }
            }
            CommitAction::CopyId(hash) => cx.write_to_clipboard(ClipboardItem::new_string(hash)),
        }
        cx.notify();
    }

    /// What going back to a commit loses, above the list.
    pub(super) fn render_resetting(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let commit = self.resetting.as_ref()?;
        let question = format!(
            "As alterações não confirmadas e os commits depois de {} serão perdidos.",
            commit.short_hash()
        );
        let event = GitEvent::Reset { commit: commit.hash.clone(), mode: ResetMode::Hard };
        let danger = cx.theme().danger;
        Some(
            h_flex()
                .flex_none()
                .px_3()
                .py_1p5()
                .gap_2()
                .border_b_1()
                .border_color(danger)
                .bg(danger.opacity(0.1))
                .child(Icon::new(AppIcon::Warning).small().flex_none().text_color(danger))
                .child(
                    div()
                        .id("reset-question")
                        .aria_label(question.clone())
                        .flex_1()
                        .min_w_0()
                        .child(question)
                        .test_support(),
                )
                .child(
                    Button::new("confirm-reset")
                        .danger()
                        .small()
                        .label("Redefinir")
                        .disabled(self.git.read(cx).is_busy())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.resetting = None;
                            cx.emit(event.clone());
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("cancel-reset")
                        .ghost()
                        .small()
                        .label("Cancelar")
                        .accessibility_label("Cancelar redefinição")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.resetting = None;
                            cx.notify();
                        })),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_depends_on_how_many_were_chosen() {
        let commit = |hash: &str| Commit {
            hash: hash.into(),
            subject: String::new(),
            author: String::new(),
            time: jiff::Timestamp::UNIX_EPOCH,
        };
        let labels = |commits: &[Commit]| -> Vec<String> {
            actions(commits).into_iter().flatten().map(|(_, label, _)| label).collect()
        };
        let all = ["a", "b", "c"].map(commit);
        assert_eq!(labels(&all[..1]).len(), 9);
        assert_eq!(labels(&all[..2]), ["Cherry-pick de 2 commits", "Comparar commits"]);
        assert_eq!(labels(&all), ["Cherry-pick de 3 commits"]);
    }
}
