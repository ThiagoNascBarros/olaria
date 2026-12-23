//! The right-click menu of a document tab, in Visual Studio's order.

use gpui_kit::{
    App, Context, Hsla, Styled as _, WeakEntity, Window,
    component::{
        Icon,
        menu::{PopupMenu, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
};
use olaria_core::editing::tab_order::CloseScope;

use super::{DocumentGit, EditorView};
use crate::{
    actions::{
        CloseDocument, NewHorizontalGroup, NewVerticalGroup, NewWindow, Save, SplitDocument,
    },
    assets::AppIcon,
    theme::accents,
};

/// What a tab, its menu or the "Janela" menu asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabCommand {
    /// A click on the tab: brings it to the front and puts the focus in it.
    Activate,
    Save,
    Close,
    CloseMany(CloseScope),
    TogglePin,
    CopyFullPath,
    OpenContainingFolder,
    /// "Comparar com a versão salva", only with unsaved changes (OLARIA-040).
    CompareWithSaved,
    Git(DocumentGit),
    NewGroup {
        vertical: bool,
    },
    MoveToGroup {
        next: bool,
    },
    /// "Nova Janela": another tab with the same document.
    NewWindow,
    /// "Dividir" or "Remover Divisão".
    ToggleSplit,
    /// The preview tab becomes a normal one.
    Promote,
}

/// What the menu needs to know about the tab and where it is.
#[derive(Debug, Clone)]
pub struct TabMenuState {
    pub name: String,
    pub pinned: bool,
    pub has_path: bool,
    pub dirty: bool,
    pub is_split: bool,
    pub groups: usize,
    /// Tabs in the group, to know whether there is anything to the left, to the right…
    pub tabs: usize,
    pub ix: usize,
}

enum Item {
    Command(TabCommand, String, Option<(AppIcon, Hsla)>, bool),
    Separator,
}

/// The items, in Visual Studio's order. Items that cannot do anything now are disabled.
fn items(state: &TabMenuState, cx: &App) -> Vec<Item> {
    let colors = accents(cx);
    let command = |command, label: &str, icon, enabled| {
        Item::Command(command, label.to_owned(), icon, enabled)
    };
    let alone = state.tabs <= 1;
    let pin = match state.pinned {
        true => (TabCommand::TogglePin, "Desafixar aba", AppIcon::PinOff),
        false => (TabCommand::TogglePin, "Fixar aba", AppIcon::Pin),
    };
    let split = match state.is_split {
        true => "Remover divisão",
        false => "Dividir",
    };
    vec![
        command(
            TabCommand::Save,
            &format!("Salvar {}", state.name),
            Some((AppIcon::Save, colors.blue)),
            state.has_path,
        ),
        command(TabCommand::Close, "Fechar", Some((AppIcon::Dismiss, colors.breakpoint)), true),
        command(
            TabCommand::CloseMany(CloseScope::AllButThis),
            "Fechar todos menos este",
            None,
            !alone,
        ),
        command(TabCommand::CloseMany(CloseScope::All), "Fechar todos os documentos", None, true),
        command(
            TabCommand::CloseMany(CloseScope::ToTheRight),
            "Fechar todos à direita",
            None,
            state.ix + 1 < state.tabs,
        ),
        command(
            TabCommand::CloseMany(CloseScope::ToTheLeft),
            "Fechar todos à esquerda",
            None,
            state.ix > 0,
        ),
        Item::Separator,
        command(pin.0, pin.1, Some((pin.2, colors.clay)), true),
        Item::Separator,
        command(
            TabCommand::CopyFullPath,
            "Copiar caminho completo",
            Some((AppIcon::Copy, colors.blue)),
            state.has_path,
        ),
        command(
            TabCommand::OpenContainingFolder,
            "Abrir pasta que contém",
            Some((AppIcon::FolderOpen, colors.amber)),
            state.has_path,
        ),
        command(
            TabCommand::CompareWithSaved,
            "Comparar com a versão salva",
            Some((AppIcon::Compare, colors.teal)),
            state.has_path && state.dirty,
        ),
        Item::Separator,
        command(
            TabCommand::Git(DocumentGit::Blame),
            "Blame (Anotar)",
            Some((AppIcon::PersonHistory, colors.clay)),
            state.has_path,
        ),
        command(
            TabCommand::Git(DocumentGit::History),
            "Exibir histórico",
            Some((AppIcon::History, colors.clay)),
            state.has_path,
        ),
        command(
            TabCommand::Git(DocumentGit::Unmodified),
            "Comparar com Não Modificado",
            Some((AppIcon::Compare, colors.teal)),
            state.has_path,
        ),
        Item::Separator,
        command(
            TabCommand::NewGroup { vertical: true },
            "Novo Grupo de Guias Vertical",
            Some((AppIcon::SplitVertical, colors.blue)),
            !alone,
        ),
        command(
            TabCommand::NewGroup { vertical: false },
            "Novo Grupo de Guias Horizontal",
            Some((AppIcon::SplitHorizontal, colors.blue)),
            !alone,
        ),
        command(
            TabCommand::MoveToGroup { next: true },
            "Mover para o próximo grupo de guias",
            Some((AppIcon::ArrowNext, colors.blue)),
            state.groups > 1,
        ),
        command(
            TabCommand::MoveToGroup { next: false },
            "Mover para o grupo de guias anterior",
            Some((AppIcon::ArrowPrevious, colors.blue)),
            state.groups > 1,
        ),
        Item::Separator,
        command(
            TabCommand::NewWindow,
            "Nova Janela",
            Some((AppIcon::WindowNew, colors.teal)),
            state.has_path,
        ),
        command(
            TabCommand::ToggleSplit,
            split,
            Some((AppIcon::SplitHorizontal, colors.teal)),
            state.has_path,
        ),
    ]
}

/// The shortcut shown next to a command; the bindings live in `actions.rs`.
fn shortcut_of(command: TabCommand) -> Option<Box<dyn gpui_kit::Action>> {
    Some(match command {
        TabCommand::Save => Box::new(Save),
        TabCommand::Close => Box::new(CloseDocument),
        TabCommand::NewGroup { vertical: true } => Box::new(NewVerticalGroup),
        TabCommand::NewGroup { vertical: false } => Box::new(NewHorizontalGroup),
        TabCommand::NewWindow => Box::new(NewWindow),
        TabCommand::ToggleSplit => Box::new(SplitDocument),
        _ => return None,
    })
}

/// Fills the popup. Choosing an item runs it on the tab `panel`.
pub(super) fn fill_tab_menu(
    mut menu: PopupMenu,
    state: &TabMenuState,
    editor: &WeakEntity<EditorView>,
    panel: gpui_kit::component::dock::PanelId,
    _: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    for item in items(state, cx) {
        menu = match item {
            Item::Separator => menu.separator(),
            Item::Command(command, label, icon, enabled) => {
                let editor = editor.clone();
                let entry = PopupMenuItem::new(label)
                    .when_some(icon, |entry, (icon, color)| {
                        entry.icon(Icon::new(icon).text_color(color))
                    })
                    .disabled(!enabled)
                    .when_some(shortcut_of(command), PopupMenuItem::action)
                    .on_click(move |_, window, cx| {
                        editor
                            .update(cx, |editor, cx| editor.tab_command(panel, command, window, cx))
                            .ok();
                    });
                menu.item(entry)
            }
        };
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_point_to_the_window_menu_commands() {
        assert!(shortcut_of(TabCommand::Close).is_some());
        assert!(shortcut_of(TabCommand::CloseMany(CloseScope::All)).is_none());
    }
}
