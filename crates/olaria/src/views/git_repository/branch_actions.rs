//! What can be done with a branch in the tree (OLARIA-057): the menu, the new name and the
//! confirmation to delete, without another window.

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::PopupMenu,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::vcs::git::{Checkout, LocalBranch, Range, References, check_branch_name};

use super::{
    BranchRow, GitEvent, GitRepositoryPanel, MenuItems, NewBranchEvent, NewBranchForm, fill_menu,
};
use crate::{
    assets::AppIcon,
    theme::{accents, ui},
};

/// A branch getting another name.
pub(super) struct Renaming {
    branch: String,
    input: Entity<InputState>,
    _subscription: Subscription,
}

/// A branch or a tag waiting for the confirmation to be deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Deleting {
    Local(String),
    Remote { remote: String, name: String },
    Tag(String),
    RemoteTag { remote: String, name: String },
}

/// What an item of the menu does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BranchAction {
    Emit(GitEvent),
    New(String),
    Rename(String),
    Delete(Deleting),
}

/// How far a branch is from its server.
pub fn distance(branch: &LocalBranch) -> String {
    if branch.upstream_gone {
        return "sem remota".into();
    }
    let part = |arrow, count| match count {
        0 => String::new(),
        count => format!("{arrow}{count}"),
    };
    format!("{} {}", part("↑", branch.ahead), part("↓", branch.behind)).trim().to_owned()
}

/// The items for a row, `None` for a line between them.
fn actions(references: &References, row: &BranchRow) -> MenuItems<BranchAction> {
    use BranchAction::{Delete, Emit, New, Rename};
    let current = references.current().map(|it| it.name.clone());
    let join = |name: &str| {
        let current = current.clone()?;
        Some([
            Some((
                AppIcon::Merge,
                format!("Mesclar “{name}” em “{current}”"),
                Emit(GitEvent::Merge(name.to_owned())),
            )),
            Some((
                AppIcon::BranchFork,
                format!("Rebasear “{current}” em “{name}”"),
                Emit(GitEvent::Rebase(name.to_owned())),
            )),
            None,
        ])
    };
    // What it brings, and not what the current one did meanwhile.
    let compare = |name: &str| {
        let from = current.clone()?;
        let label = format!("Comparar com “{from}”");
        let range = Range { from, to: Some(name.to_owned()), since_base: true };
        Some([Some((AppIcon::BranchCompare, label, Emit(GitEvent::Compare(range)))), None])
    };
    let checkout = |target| {
        Some((AppIcon::Checkmark, "Fazer checkout".to_owned(), Emit(GitEvent::Switch(target))))
    };
    let new = |name: &str| {
        Some((AppIcon::Add, format!("Nova branch a partir de “{name}”..."), New(name.to_owned())))
    };
    let mut items = Vec::new();
    match row {
        BranchRow::Group { .. } => {}
        BranchRow::Local(index) => {
            let Some(branch) = references.local.get(*index) else { return items };
            let name = branch.name.clone();
            if !branch.is_current {
                items.push(checkout(Checkout::Branch(name.clone())));
            }
            items.extend([new(&name), None]);
            if !branch.is_current {
                items.extend(compare(&name).into_iter().flatten());
                items.extend(join(&name).into_iter().flatten());
            }
            let same_name = references.remote.iter().find(|it| it.name == name);
            match (&branch.upstream, same_name) {
                (Some(upstream), _) => items.push(Some((
                    AppIcon::Dismiss,
                    format!("Deixar de acompanhar “{upstream}”"),
                    Emit(GitEvent::SetUpstream { branch: name.clone(), upstream: None }),
                ))),
                (None, Some(remote)) => items.push(Some((
                    AppIcon::Sync,
                    format!("Acompanhar “{}”", remote.full_name()),
                    Emit(GitEvent::SetUpstream {
                        branch: name.clone(),
                        upstream: Some(remote.full_name()),
                    }),
                ))),
                (None, None) => {}
            }
            items.push(Some((AppIcon::Rename, "Renomear".into(), Rename(name.clone()))));
            if !branch.is_current {
                items.push(Some((
                    AppIcon::Delete,
                    "Excluir".into(),
                    Delete(Deleting::Local(name)),
                )));
            }
        }
        BranchRow::Remote(index) => {
            let Some(branch) = references.remote.get(*index) else { return items };
            let (remote, name) = (branch.remote.clone(), branch.name.clone());
            let target = Checkout::Remote { remote: remote.clone(), name: name.clone() };
            items.extend([checkout(target), new(&branch.full_name()), None]);
            items.extend(compare(&branch.full_name()).into_iter().flatten());
            items.extend(join(&branch.full_name()).into_iter().flatten());
            items.push(Some((
                AppIcon::Delete,
                format!("Excluir de {remote}"),
                Delete(Deleting::Remote { remote, name }),
            )));
        }
        BranchRow::Tag(index) => {
            let Some(tag) = references.tags.get(*index) else { return items };
            let name = tag.name.clone();
            items.extend([checkout(Checkout::Detached(name.clone())), new(&name), None]);
            for remote in &references.remotes {
                let push = GitEvent::PushTag { remote: remote.clone(), name: name.clone() };
                items.push(Some((AppIcon::Send, format!("Enviar para {remote}"), Emit(push))));
            }
            let delete = Delete(Deleting::Tag(name.clone()));
            items.push(Some((AppIcon::Delete, "Excluir local".into(), delete)));
            for remote in &references.remotes {
                let (remote, name) = (remote.clone(), name.clone());
                let label = format!("Excluir de {remote}");
                let delete = Delete(Deleting::RemoteTag { remote, name });
                items.push(Some((AppIcon::Delete, label, delete)));
            }
        }
    }
    items
}

impl GitRepositoryPanel {
    pub(super) fn branch_menu(
        &self,
        row: &BranchRow,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static + use<>
    {
        fill_menu(self, actions(&self.references, row), Self::act, cx)
    }

    fn act(&mut self, action: &BranchAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            BranchAction::Emit(event) => cx.emit(event.clone()),
            BranchAction::New(base) => self.start_branch(Some(base.clone()), window, cx),
            BranchAction::Rename(name) => self.start_renaming(name.clone(), window, cx),
            BranchAction::Delete(deleting) => {
                self.git.update(cx, |git, cx| git.set_unmerged(None, cx));
                self.deleting = Some(deleting.clone());
                self.reveal_branches();
                cx.notify();
            }
        }
    }

    /// "Nova branch", on top of the tree.
    pub fn start_branch(
        &mut self,
        base: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = cx.new(|cx| NewBranchForm::new(&self.references, base, window, cx));
        let subscription = cx.subscribe(&form, |this, _, event: &NewBranchEvent, cx| {
            this.new_branch = None;
            if let NewBranchEvent::Create(new) = event {
                cx.emit(GitEvent::CreateBranch(new.clone()));
            }
            cx.notify();
        });
        self.new_tag = None;
        self.new_branch = Some((form, subscription));
        self.reveal_branches();
        cx.notify();
    }

    pub(super) fn start_renaming(
        &mut self,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(branch.clone()));
        let subscription = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            match event {
                InputEvent::PressEnter { .. } => this.finish_renaming(true, window, cx),
                // Leaving the field gives up: renaming a branch by accident is hard to notice.
                InputEvent::Blur => this.finish_renaming(false, window, cx),
                InputEvent::Change => cx.notify(),
                InputEvent::Focus => {}
            }
        });
        input.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
        self.renaming = Some(Renaming { branch, input, _subscription: subscription });
        self.reveal_branches();
        cx.notify();
    }

    fn finish_renaming(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(renaming) = &self.renaming else { return };
        let new = renaming.input.read(cx).value().trim().to_owned();
        if accept && check_branch_name(&new).is_err() {
            return;
        }
        let Some(Renaming { branch, .. }) = self.renaming.take() else { return };
        self.focus_handle.focus(window, cx);
        if accept && new != branch {
            cx.emit(GitEvent::RenameBranch { branch, new });
        }
        cx.notify();
    }

    /// `F2` renames the branch whose history shows.
    pub(super) fn on_branch_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "f2" || !self.focus_handle.is_focused(window) {
            return;
        }
        let branch = match &self.reference {
            Some(name) => name.strip_prefix("refs/heads/").map(str::to_owned),
            None => self.references.current().map(|it| it.name.clone()),
        };
        if let Some(branch) = branch {
            cx.stop_propagation();
            self.start_renaming(branch, window, cx);
        }
    }

    /// The row of a branch that is getting another name, in place of the usual one.
    pub(super) fn render_changing(
        &self,
        row: &BranchRow,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let BranchRow::Local(index) = row else { return None };
        let name = &self.references.local.get(*index)?.name;
        let renaming = self.renaming.as_ref().filter(|it| it.branch == *name)?;
        Some(self.render_renaming(renaming, cx))
    }

    /// The question before deleting, on top of the tree: a row has no room for it.
    pub(super) fn render_deleting(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let deleting = self.deleting.clone()?;
        // The first try found commits that would be lost.
        let is_unmerged = matches!(&deleting, Deleting::Local(name) if self.git.read(cx).unmerged() == Some(name));
        let question = match &deleting {
            Deleting::Local(name) if is_unmerged => {
                format!("{name} tem commits que não estão em nenhuma outra branch.")
            }
            Deleting::Local(name) => format!("Excluir {name}?"),
            Deleting::Tag(name) => format!("Excluir a marca {name} daqui?"),
            Deleting::Remote { remote, name } => format!("Excluir {name} de {remote}?"),
            Deleting::RemoteTag { remote, name } => {
                format!("Excluir a marca {name} de {remote}, para todos?")
            }
        };
        let confirm = if is_unmerged { "Excluir mesmo assim" } else { "Excluir" };
        let is_tag = matches!(deleting, Deleting::Tag(_) | Deleting::RemoteTag { .. });
        let what = if is_tag { "marca" } else { "branch" };
        let event = match deleting {
            Deleting::Local(branch) => GitEvent::DeleteBranch { branch, force: is_unmerged },
            Deleting::Remote { remote, name } => GitEvent::DeleteRemoteBranch { remote, name },
            Deleting::Tag(name) => GitEvent::DeleteTag(name),
            Deleting::RemoteTag { remote, name } => GitEvent::DeleteRemoteTag { remote, name },
        };
        let is_busy = self.git.read(cx).is_busy();
        let buttons = h_flex()
            .gap_1()
            .child(
                Button::new("confirm-delete-branch")
                    .danger()
                    .xsmall()
                    .label(confirm)
                    .accessibility_label(format!("Confirmar exclusão da {what}"))
                    .loading(is_busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if is_tag {
                            // Nothing else can be missing; the tags of a server are not read.
                            this.deleting = None;
                        }
                        cx.emit(event.clone());
                    })),
            )
            .child(
                Button::new("keep-branch")
                    .ghost()
                    .xsmall()
                    .label("Cancelar")
                    .accessibility_label(format!("Manter a {what}"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.deleting = None;
                        cx.notify();
                    })),
            );
        let text =
            div().id("delete-question").aria_label(question.clone()).child(question).test_support();
        let block = v_flex().p_2().gap_1p5().bg(cx.theme().list_active);
        Some(block.child(text).child(buttons).into_any_element())
    }

    /// Stops asking about a branch that is no longer there.
    pub(super) fn forget_deleted(&mut self) {
        let references = &self.references;
        self.deleting = self.deleting.take().filter(|deleting| match deleting {
            Deleting::Local(name) => references.local.iter().any(|it| it.name == *name),
            Deleting::Remote { remote, name } => {
                references.remote.iter().any(|it| it.remote == *remote && it.name == *name)
            }
            Deleting::Tag(name) => references.tags.iter().any(|it| it.name == *name),
            Deleting::RemoteTag { remote, .. } => references.remotes.contains(remote),
        });
    }

    /// Outside any branch, new commits are easy to lose.
    pub(super) fn render_detached(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let status = self.git.read(cx).status()?;
        let is_detached = self.references.head.is_some()
            && self.references.current().is_none()
            // A rebase is also outside until it ends.
            && status.operation.is_none();
        if !is_detached {
            return None;
        }
        let warning = "Você está fora de uma branch: os commits novos não ficam em nenhuma.";
        let create = Button::new("branch-here")
            .outline()
            .xsmall()
            .label("Criar branch aqui")
            .on_click(cx.listener(|this, _, window, cx| this.start_branch(None, window, cx)));
        let text = div().id("detached").aria_label(warning).child(warning).test_support();
        let block = v_flex().p_2().gap_1p5().bg(cx.theme().warning.opacity(0.12));
        Some(block.child(text).child(h_flex().child(create)).into_any_element())
    }

    fn render_renaming(&self, renaming: &Renaming, cx: &mut Context<Self>) -> AnyElement {
        let value = renaming.input.read(cx).value();
        let is_wrong = check_branch_name(value.trim()).is_err();
        h_flex()
            .id("renaming-branch")
            .w_full()
            .h(ui(24.))
            .pl(ui(24.))
            .pr_1()
            .gap_1()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.finish_renaming(false, window, cx);
                }
            }))
            .child(Icon::new(AppIcon::Branch).small().flex_none().text_color(accents(cx).clay))
            .child(
                Input::new(&renaming.input)
                    .id("branch-name")
                    .xsmall()
                    .aria_label("Novo nome da branch")
                    .when(is_wrong, |input| input.border_color(cx.theme().danger)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_how_far_the_server_is() {
        let branch = |ahead, behind, upstream_gone| LocalBranch {
            ahead,
            behind,
            upstream_gone,
            ..LocalBranch::default()
        };
        assert_eq!(distance(&branch(2, 1, false)), "↑2 ↓1");
        assert_eq!(distance(&branch(0, 3, false)), "↓3");
        assert_eq!(distance(&branch(0, 0, false)), "");
        assert_eq!(distance(&branch(0, 0, true)), "sem remota");
    }

    #[test]
    fn the_branch_in_use_cannot_be_joined_to_itself_or_deleted() {
        let branch = |name: &str, is_current| LocalBranch {
            name: name.into(),
            is_current,
            ..LocalBranch::default()
        };
        let references = References {
            local: vec![branch("main", true), branch("x", false)],
            ..References::default()
        };
        let labels = |index| -> Vec<String> {
            let items = actions(&references, &BranchRow::Local(index));
            items.into_iter().flatten().map(|(_, label, _)| label).collect()
        };
        assert_eq!(labels(0), ["Nova branch a partir de “main”...", "Renomear"]);
        assert!(labels(1).contains(&"Mesclar “x” em “main”".to_owned()));
        assert!(labels(1).contains(&"Rebasear “main” em “x”".to_owned()));
        assert!(labels(1).contains(&"Excluir".to_owned()));
    }
}
