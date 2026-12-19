//! Where tabs go in a group, as in Visual Studio: pinned tabs on the left, the preview tab on
//! the right, and the "Fechar todos…" commands leaving pinned tabs alone.

/// What the order rules need to know about a tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TabFlags {
    pub pinned: bool,
    pub preview: bool,
}

impl TabFlags {
    pub const PLAIN: Self = Self { pinned: false, preview: false };
    pub const PINNED: Self = Self { pinned: true, preview: false };
    pub const PREVIEW: Self = Self { pinned: false, preview: true };
}

/// The "Fechar…" commands of a tab's menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseScope {
    All,
    AllButThis,
    ToTheRight,
    ToTheLeft,
}

fn pinned_count(tabs: &[TabFlags]) -> usize {
    tabs.iter().filter(|tab| tab.pinned).count()
}

/// Where a newly opened tab goes. `at_left` is the "Inserir abas novas à esquerda" option: then
/// it goes right after the pinned tabs; otherwise at the end, but before the preview tab.
pub fn insert_index(tabs: &[TabFlags], at_left: bool) -> usize {
    if at_left {
        return pinned_count(tabs);
    }
    match tabs.iter().rposition(|tab| tab.preview) {
        Some(preview) => preview,
        None => tabs.len(),
    }
}

/// Where the preview tab goes: always the last one.
pub fn preview_index(tabs: &[TabFlags]) -> usize {
    tabs.len()
}

/// Where the tab at `ix` moves when it is pinned or unpinned, counted in the group without it.
/// Pinning puts it after the tabs already pinned, in the order they were pinned; unpinning puts it
/// first among the others.
pub fn pin_index(tabs: &[TabFlags], ix: usize) -> usize {
    let others = tabs.iter().enumerate().filter(|(other, _)| *other != ix);
    others.filter(|(_, tab)| tab.pinned).count()
}

/// Indexes of the tabs a "Fechar…" command closes. Pinned tabs are never among them.
pub fn close_targets(tabs: &[TabFlags], ix: usize, scope: CloseScope) -> Vec<usize> {
    let included = |other: usize| match scope {
        CloseScope::All => true,
        CloseScope::AllButThis => other != ix,
        CloseScope::ToTheRight => other > ix,
        CloseScope::ToTheLeft => other < ix,
    };
    (0..tabs.len()).filter(|&other| included(other) && !tabs[other].pinned).collect()
}

/// The next or previous tab in a group, going around at the ends.
pub fn cycle(len: usize, current: usize, forward: bool) -> usize {
    match (len, forward) {
        (0, _) => 0,
        (_, true) => (current + 1) % len,
        (_, false) => (current + len - 1) % len,
    }
}

/// Recently used order, most recent first: `used` moves to the front.
pub fn touch<T: PartialEq>(recent: &mut Vec<T>, used: T) {
    recent.retain(|item| *item != used);
    recent.insert(0, used);
}

/// The title of one of a document's tabs. With more than one tab, each gets its number, like
/// "Pedido.cs:1" and "Pedido.cs:2".
pub fn view_title(name: &str, view: u8, views: usize) -> String {
    match views {
        0 | 1 => name.to_owned(),
        _ => format!("{name}:{}", view.max(1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: TabFlags = TabFlags::PINNED;
    const N: TabFlags = TabFlags::PLAIN;
    const V: TabFlags = TabFlags::PREVIEW;

    #[test]
    fn new_tabs_go_before_the_preview_or_after_the_pinned() {
        assert_eq!(insert_index(&[P, N, V], false), 2);
        assert_eq!(insert_index(&[P, N], false), 2);
        assert_eq!(insert_index(&[P, P, N, V], true), 2);
        assert_eq!(insert_index(&[], true), 0);
        assert_eq!(preview_index(&[P, N]), 2);
    }

    #[test]
    fn pinning_keeps_the_order_in_which_tabs_were_pinned() {
        // The third tab joins the pinned ones after the first.
        assert_eq!(pin_index(&[P, N, N], 2), 1);
        // Unpinning the first pinned tab puts it after the one still pinned.
        assert_eq!(pin_index(&[P, P, N], 0), 1);
        assert_eq!(pin_index(&[N, N], 1), 0);
    }

    #[test]
    fn close_commands_skip_pinned_tabs() {
        let tabs = [P, N, N, P, N];
        assert_eq!(close_targets(&tabs, 2, CloseScope::All), [1, 2, 4]);
        assert_eq!(close_targets(&tabs, 2, CloseScope::AllButThis), [1, 4]);
        assert_eq!(close_targets(&tabs, 2, CloseScope::ToTheRight), [4]);
        assert_eq!(close_targets(&tabs, 2, CloseScope::ToTheLeft), [1]);
        assert!(close_targets(&[P], 0, CloseScope::All).is_empty());
    }

    #[test]
    fn cycle_goes_around() {
        assert_eq!(cycle(3, 2, true), 0);
        assert_eq!(cycle(3, 0, false), 2);
        assert_eq!(cycle(0, 0, true), 0);
    }

    #[test]
    fn touch_moves_to_the_front() {
        let mut recent = vec![1, 2, 3];
        touch(&mut recent, 3);
        assert_eq!(recent, [3, 1, 2]);
        touch(&mut recent, 4);
        assert_eq!(recent, [4, 3, 1, 2]);
    }

    #[test]
    fn views_are_numbered_only_when_there_are_several() {
        assert_eq!(view_title("Pedido.cs", 0, 1), "Pedido.cs");
        assert_eq!(view_title("Pedido.cs", 0, 2), "Pedido.cs:1");
        assert_eq!(view_title("Pedido.cs", 2, 2), "Pedido.cs:2");
    }
}
