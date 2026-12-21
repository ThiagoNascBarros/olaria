//! The right-click menu of the tree, drawn from the model of `context_menu.rs`.

use gpui_kit::{
    Context, WeakEntity, Window,
    component::{
        Icon,
        menu::{PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
};

use super::ExplorerPanel;
use crate::{
    actions::{
        ExplorerCopy, ExplorerCut, ExplorerDelete, ExplorerNewItem, ExplorerOpen, ExplorerPaste,
        ExplorerProperties, ExplorerRename,
    },
    views::editor::context_menu::{ExplorerCommand, MenuItem, Target, TargetKind},
};

/// Whether the menu (or one of its submenus) offers the command, enabled.
pub(super) fn offers(items: &[MenuItem], wanted: ExplorerCommand) -> bool {
    items.iter().any(|item| match item {
        MenuItem::Command { command, enabled, .. } => *command == wanted && *enabled,
        MenuItem::Submenu { items, .. } => offers(items, wanted),
        MenuItem::Separator => false,
    })
}

/// The shortcut shown next to a command; the binding lives in `actions.rs`.
///
/// Ctrl+Shift+B builds the whole solution, so only the solution's "Compilar" shows it. The project's
/// "Compilar" builds just that project and shows no shortcut, as in Visual Studio.
fn shortcut_of(command: ExplorerCommand, kind: TargetKind) -> Option<Box<dyn gpui_kit::Action>> {
    Some(match command {
        ExplorerCommand::Open => Box::new(ExplorerOpen),
        ExplorerCommand::NewItem => Box::new(ExplorerNewItem),
        ExplorerCommand::Rename => Box::new(ExplorerRename),
        ExplorerCommand::Delete => Box::new(ExplorerDelete),
        ExplorerCommand::Copy => Box::new(ExplorerCopy),
        ExplorerCommand::Cut => Box::new(ExplorerCut),
        ExplorerCommand::Paste => Box::new(ExplorerPaste),
        ExplorerCommand::Properties => Box::new(ExplorerProperties),
        ExplorerCommand::Build if kind == TargetKind::Solution => Box::new(crate::actions::Build),
        _ => return None,
    })
}

/// Fills the popup with the menu model. Choosing a command emits it for `target`.
pub(super) fn fill_menu(
    mut menu: PopupMenu,
    items: &[MenuItem],
    explorer: &WeakEntity<ExplorerPanel>,
    target: &Target,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    for item in items {
        menu = match item {
            MenuItem::Separator => menu.separator(),
            MenuItem::Command { command, label, icon, enabled } => {
                let (command, explorer, target) = (*command, explorer.clone(), target.clone());
                let entry = PopupMenuItem::new(*label)
                    .icon(Icon::new(*icon))
                    .disabled(!enabled)
                    .when_some(shortcut_of(command, target.kind), PopupMenuItem::action)
                    .on_click(move |_, _, cx| {
                        let target = target.clone();
                        explorer.update(cx, |this, cx| this.run(command, target, cx)).ok();
                    });
                menu.item(entry)
            }
            MenuItem::Submenu { label, icon, items } => {
                let (items, explorer, target) = (items.clone(), explorer.clone(), target.clone());
                menu.submenu_with_icon(
                    Some(Icon::new(*icon)),
                    *label,
                    window,
                    cx,
                    move |menu, window, cx| fill_menu(menu, &items, &explorer, &target, window, cx),
                )
            }
        };
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_shortcut_is_shown_only_on_the_solution() {
        assert!(shortcut_of(ExplorerCommand::Build, TargetKind::Solution).is_some());
        assert!(shortcut_of(ExplorerCommand::Build, TargetKind::Project).is_none());
    }
}
