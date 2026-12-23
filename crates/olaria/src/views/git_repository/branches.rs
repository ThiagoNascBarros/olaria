//! The tree of branches, remote branches and tags.

use std::ops::Range;

use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        menu::ContextMenuExt as _,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    uniform_list,
};
use olaria_core::vcs::git::{Checkout, References};

use super::{GitEvent, GitRepositoryPanel, distance};
use crate::{
    assets::AppIcon,
    theme::{accents, ui},
};

const LOCAL: &str = "Local";
const TAGS: &str = "Marcas";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchRow {
    Group { name: SharedString, count: usize },
    Local(usize),
    Remote(usize),
    Tag(usize),
}

/// Without `refs/heads/` and the like.
pub(super) fn short_name(name: &str) -> &str {
    let kinds = ["refs/heads/", "refs/remotes/", "refs/tags/"];
    kinds.iter().find_map(|kind| name.strip_prefix(kind)).unwrap_or(name)
}

fn remote_group(remote: &str) -> SharedString {
    format!("Remotos › {remote}").into()
}

/// The groups with what matches the filter. A filter opens every group.
pub fn branch_rows(
    references: &References,
    filter: &str,
    is_closed: impl Fn(&SharedString) -> bool,
) -> Vec<BranchRow> {
    let filter = filter.trim().to_lowercase();
    let matches = |name: &str| filter.is_empty() || name.to_lowercase().contains(&filter);
    let mut rows = Vec::new();
    let mut add = |name: SharedString, found: Vec<BranchRow>| {
        if found.is_empty() {
            return;
        }
        let is_open = !filter.is_empty() || !is_closed(&name);
        rows.push(BranchRow::Group { name, count: found.len() });
        if is_open {
            rows.extend(found);
        }
    };
    let local = references.local.iter().enumerate().filter(|(_, it)| matches(&it.name));
    add(LOCAL.into(), local.map(|(index, _)| BranchRow::Local(index)).collect());
    let mut remotes: Vec<&str> = references.remote.iter().map(|it| it.remote.as_str()).collect();
    remotes.dedup();
    for remote in remotes {
        let found = references.remote.iter().enumerate();
        let found = found.filter(|(_, it)| it.remote == remote && matches(&it.full_name()));
        add(remote_group(remote), found.map(|(index, _)| BranchRow::Remote(index)).collect());
    }
    let tags = references.tags.iter().enumerate().filter(|(_, it)| matches(&it.name));
    add(TAGS.into(), tags.map(|(index, _)| BranchRow::Tag(index)).collect());
    rows
}

impl GitRepositoryPanel {
    pub(super) fn render_branches(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let filter = self.branch_filter.read(cx).value();
        let rows = branch_rows(&self.references, &filter, |name| self.closed_groups.contains(name));
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .p_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Input::new(&self.branch_filter)
                            .id("branch-filter")
                            .small()
                            .aria_label("Filtrar branches")
                            .prefix(Icon::new(IconName::Search).small())
                            .cleanable(true),
                    )
                    .child(
                        Button::new("new-branch-button")
                            .ghost()
                            .small()
                            .icon(Icon::new(AppIcon::Add))
                            .tooltip("Nova branch")
                            .accessibility_label("Nova branch")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_branch(None, window, cx);
                            })),
                    ),
            )
            .children(self.render_detached(cx))
            .children(self.new_branch.as_ref().map(|(form, _)| form.clone()))
            .children(self.new_tag.as_ref().map(|(form, _)| form.clone()))
            .children(self.render_deleting(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        uniform_list(
                            "branches",
                            rows.len(),
                            cx.processor(move |this, range: Range<usize>, _, cx| {
                                let rows = rows.get(range.clone()).unwrap_or_default();
                                let rows = range.zip(rows);
                                rows.map(|(at, row)| this.render_branch(at, row, cx)).collect()
                            }),
                        )
                        .track_scroll(&self.branch_scroll)
                        .size_full(),
                    )
                    .vertical_scrollbar(&self.branch_scroll),
            )
    }

    fn render_branch(&self, at: usize, row: &BranchRow, cx: &mut Context<Self>) -> AnyElement {
        if let Some(changing) = self.render_changing(row, cx) {
            return changing;
        }
        let muted = cx.theme().muted_foreground;
        let colors = accents(cx);
        let line = h_flex().id(("branch-row", at)).w_full().h(ui(24.)).pr_2().gap_1();
        let (full_name, label, shown, icon, color) = match row {
            BranchRow::Group { name, count } => {
                let is_open = !self.closed_groups.contains(name);
                let chevron = if is_open { IconName::ChevronDown } else { IconName::ChevronRight };
                let name = name.clone();
                return line
                    .aria_label(format!("Grupo: {name}"))
                    .pl_2()
                    .font_semibold()
                    .child(Icon::new(chevron).size(ui(12.)))
                    .child(div().flex_1().truncate().child(name.clone()))
                    .child(div().text_xs().text_color(muted).child(count.to_string()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.closed_groups.remove(&name) {
                            this.closed_groups.insert(name.clone());
                        }
                        cx.notify();
                    }))
                    .test_support()
                    .into_any_element();
            }
            BranchRow::Local(index) => {
                let Some(it) = self.references.local.get(*index) else {
                    return line.into_any_element();
                };
                let full = format!("refs/heads/{}", it.name);
                (full, "Branch", it.name.clone(), AppIcon::Branch, colors.clay)
            }
            BranchRow::Remote(index) => {
                let Some(it) = self.references.remote.get(*index) else {
                    return line.into_any_element();
                };
                let full = format!("refs/remotes/{}", it.full_name());
                (full, "Remota", it.name.clone(), AppIcon::Branch, colors.blue)
            }
            BranchRow::Tag(index) => {
                let Some(it) = self.references.tags.get(*index) else {
                    return line.into_any_element();
                };
                let full = format!("refs/tags/{}", it.name);
                (full, "Marca", it.name.clone(), AppIcon::Tag, colors.amber)
            }
        };
        let local = match row {
            BranchRow::Local(index) => self.references.local.get(*index),
            _ => None,
        };
        let is_current = local.is_some_and(|branch| branch.is_current);
        let distance = local.map(distance);
        let is_shown = !self.all_branches
            && match &self.reference {
                Some(name) => *name == full_name,
                None => is_current,
            };
        let switch =
            match row {
                BranchRow::Local(_) if !is_current => Some(Checkout::Branch(shown.clone())),
                BranchRow::Remote(index) => self.references.remote.get(*index).map(|it| {
                    Checkout::Remote { remote: it.remote.clone(), name: it.name.clone() }
                }),
                _ => None,
            };
        let menu = self.branch_menu(row, cx);
        line.aria_label(format!("{label}: {}", short_name(&full_name)))
            .pl(ui(24.))
            .when(is_shown, |line| line.bg(cx.theme().list_active))
            .when(!is_shown, |line| line.hover(|it| it.bg(cx.theme().list_hover)))
            .child(Icon::new(icon).small().flex_none().text_color(color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(is_current, |name| name.font_semibold())
                    .child(shown),
            )
            .children(
                distance.map(|text| div().flex_none().text_xs().text_color(muted).child(text)),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                match event.click_count() {
                    2 => switch.iter().for_each(|name| cx.emit(GitEvent::Switch(name.clone()))),
                    _ => {
                        this.focus_handle.focus(window, cx);
                        let name = (!is_current).then(|| full_name.clone());
                        this.show_reference(name, cx);
                    }
                }
            }))
            .test_support()
            .context_menu(menu)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use olaria_core::vcs::git::{LocalBranch, RemoteBranch, Tag};

    use super::*;

    fn references() -> References {
        let local = |name: &str| LocalBranch { name: name.into(), ..Default::default() };
        let remote = |remote: &str, name: &str| RemoteBranch {
            remote: remote.into(),
            name: name.into(),
            hash: String::new(),
        };
        References {
            local: vec![local("feature/frete"), local("main")],
            remote: vec![remote("ana", "main"), remote("origin", "Frete-2")],
            tags: vec![Tag { name: "v1".into(), hash: String::new() }],
            ..References::default()
        }
    }

    #[test]
    fn groups_what_there_is() {
        let all = branch_rows(&references(), "", |name| name == LOCAL);
        let group = |name: &str, count| BranchRow::Group { name: name.to_owned().into(), count };
        assert_eq!(
            all,
            [
                group("Local", 2),
                group("Remotos › ana", 1),
                BranchRow::Remote(0),
                group("Remotos › origin", 1),
                BranchRow::Remote(1),
                group("Marcas", 1),
                BranchRow::Tag(0),
            ]
        );
        // The filter looks inside closed groups and drops the empty ones.
        let found = branch_rows(&references(), "FRETE", |_| true);
        assert_eq!(
            found,
            [
                group("Local", 1),
                BranchRow::Local(0),
                group("Remotos › origin", 1),
                BranchRow::Remote(1),
            ]
        );
        assert!(branch_rows(&References::default(), "", |_| false).is_empty());
    }

    #[test]
    fn names_are_read_without_their_kind() {
        assert_eq!(short_name("refs/heads/feature/x"), "feature/x");
        assert_eq!(short_name("refs/remotes/origin/x"), "origin/x");
        assert_eq!(short_name("HEAD"), "HEAD");
    }
}
