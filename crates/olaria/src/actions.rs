//! Ações, atalhos e o menu do aplicativo.

use gpui_kit::{
    App, KeyBinding, Menu, MenuItem, SharedString, actions,
    component::{GlobalState, input},
};

actions!([
    NewProject,
    OpenProject,
    OpenFolder,
    Save,
    SaveAll,
    CloseDocument,
    CloseSolution,
    Quit,
    ToggleExplorer,
    ToggleOutput,
    UseSystemTheme,
    UseLightTheme,
    UseDarkTheme,
]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-n", NewProject, None),
        KeyBinding::new("ctrl-shift-o", OpenProject, None),
        KeyBinding::new("ctrl-s", Save, None),
        KeyBinding::new("ctrl-shift-s", SaveAll, None),
        KeyBinding::new("ctrl-f4", CloseDocument, None),
        KeyBinding::new("ctrl-w", CloseDocument, None),
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("ctrl-alt-l", ToggleExplorer, None),
        KeyBinding::new("ctrl-alt-o", ToggleOutput, None),
    ]);
}

pub fn set_menus(cx: &mut App) {
    let menu = |name: &str, items| Menu {
        name: SharedString::from(name.to_owned()),
        items,
        disabled: false,
    };
    let menus = [
        menu(
            "Arquivo",
            vec![
                MenuItem::action("Novo projeto...", NewProject),
                MenuItem::action("Abrir projeto ou solução...", OpenProject),
                MenuItem::action("Abrir pasta...", OpenFolder),
                MenuItem::separator(),
                MenuItem::action("Salvar", Save),
                MenuItem::action("Salvar tudo", SaveAll),
                MenuItem::separator(),
                MenuItem::action("Fechar aba", CloseDocument),
                MenuItem::action("Fechar solução", CloseSolution),
                MenuItem::separator(),
                MenuItem::action("Sair", Quit),
            ],
        ),
        menu(
            "Editar",
            vec![
                MenuItem::action("Desfazer", input::Undo),
                MenuItem::action("Refazer", input::Redo),
                MenuItem::separator(),
                MenuItem::action("Recortar", input::Cut),
                MenuItem::action("Copiar", input::Copy),
                MenuItem::action("Colar", input::Paste),
                MenuItem::action("Selecionar tudo", input::SelectAll),
                MenuItem::separator(),
                MenuItem::action("Localizar", input::Search),
            ],
        ),
        menu(
            "Exibir",
            vec![
                MenuItem::action("Gerenciador de soluções", ToggleExplorer),
                MenuItem::action("Saída", ToggleOutput),
                MenuItem::separator(),
                MenuItem::action("Tema do sistema", UseSystemTheme),
                MenuItem::action("Tema claro", UseLightTheme),
                MenuItem::action("Tema escuro", UseDarkTheme),
            ],
        ),
    ];
    GlobalState::global_mut(cx).set_app_menus(menus.into_iter().map(Menu::owned).collect());
}
