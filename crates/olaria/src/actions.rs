//! Ações, atalhos e o menu do aplicativo.

use gpui_kit::{
    App, KeyBinding, Menu, MenuItem, NoAction, SharedString, actions,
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
    ShowProblems,
    FindInFiles,
    GoToFile,
    RenameSymbol,
    FindReferences,
    FormatDocument,
    Build,
    Rebuild,
    Clean,
    Debug,
    Run,
    Watch,
    SendRequest,
    Stop,
    Pause,
    StepOver,
    StepInto,
    StepOut,
    ToggleBreakpoint,
    EditCondition,
    RunTests,
    ShowTests,
    ShowGit,
    ShowHistory,
    NewTerminal,
    ManagePackages,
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
        KeyBinding::new("ctrl-alt-e", ShowProblems, None),
        KeyBinding::new("ctrl-shift-f", FindInFiles, None),
        KeyBinding::new("ctrl-p", GoToFile, None),
        KeyBinding::new("ctrl-t", GoToFile, None),
        KeyBinding::new("ctrl-shift-b", Build, None),
        KeyBinding::new("f5", Debug, None),
        KeyBinding::new("ctrl-f5", Run, None),
        KeyBinding::new("alt-f10", Watch, None),
        KeyBinding::new("ctrl-alt-r", SendRequest, None),
        KeyBinding::new("shift-f5", Stop, None),
        KeyBinding::new("f9", ToggleBreakpoint, None),
        KeyBinding::new("shift-f9", EditCondition, None),
        KeyBinding::new("ctrl-shift-t", RunTests, None),
        KeyBinding::new("ctrl-shift-g", ShowGit, None),
        KeyBinding::new("f10", StepOver, None),
        KeyBinding::new("f11", StepInto, None),
        KeyBinding::new("shift-f11", StepOut, None),
        KeyBinding::new("ctrl-`", NewTerminal, None),
        KeyBinding::new("f2", RenameSymbol, None),
        KeyBinding::new("shift-f12", FindReferences, None),
        KeyBinding::new("shift-alt-f", FormatDocument, None),
        KeyBinding::new("f12", input::GoToDefinition, Some("Input")),
        KeyBinding::new("ctrl-space", input::ShowCompletions, Some("Input")),
        KeyBinding::new("alt-enter", input::ToggleCodeActions, Some("Input")),
    ]);
    // No terminal, estas combinações são do programa que está rodando.
    let keys = ["ctrl-s", "ctrl-w", "ctrl-p", "ctrl-t", "ctrl-q"];
    cx.bind_keys(keys.map(|key| KeyBinding::new(key, NoAction, Some("Terminal"))));
}

/// Monta o menu. Os itens que agem no editor ficam desabilitados quando ele não está na tela.
pub fn set_menus(has_editor: bool, cx: &mut App) {
    let in_editor = |item: MenuItem| item.disabled(!has_editor);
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
                in_editor(MenuItem::action("Salvar", Save)),
                in_editor(MenuItem::action("Salvar tudo", SaveAll)),
                MenuItem::separator(),
                in_editor(MenuItem::action("Fechar aba", CloseDocument)),
                in_editor(MenuItem::action("Fechar solução", CloseSolution)),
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
                in_editor(MenuItem::action("Localizar em arquivos", FindInFiles)),
                in_editor(MenuItem::action("Ir para arquivo...", GoToFile)),
                MenuItem::separator(),
                in_editor(MenuItem::action("Ir para definição", input::GoToDefinition)),
                in_editor(MenuItem::action("Localizar referências", FindReferences)),
                in_editor(MenuItem::action("Renomear símbolo...", RenameSymbol)),
                in_editor(MenuItem::action("Ações rápidas", input::ToggleCodeActions)),
                in_editor(MenuItem::action("Formatar documento", FormatDocument)),
            ],
        ),
        menu(
            "Exibir",
            vec![
                in_editor(MenuItem::action("Gerenciador de soluções", ToggleExplorer)),
                in_editor(MenuItem::action("Saída", ToggleOutput)),
                in_editor(MenuItem::action("Lista de erros", ShowProblems)),
                MenuItem::separator(),
                MenuItem::action("Tema do sistema", UseSystemTheme),
                MenuItem::action("Tema claro", UseLightTheme),
                MenuItem::action("Tema escuro", UseDarkTheme),
            ],
        ),
        menu(
            "Git",
            vec![
                in_editor(MenuItem::action("Alterações", ShowGit)),
                in_editor(MenuItem::action("Histórico", ShowHistory)),
            ],
        ),
        menu(
            "Compilar",
            vec![
                in_editor(MenuItem::action("Compilar solução", Build)),
                in_editor(MenuItem::action("Recompilar tudo", Rebuild)),
                in_editor(MenuItem::action("Limpar", Clean)),
            ],
        ),
        menu(
            "Depurar",
            vec![
                in_editor(MenuItem::action("Iniciar ou continuar", Debug)),
                in_editor(MenuItem::action("Iniciar sem depurar", Run)),
                in_editor(MenuItem::action("Iniciar com Hot Reload", Watch)),
                in_editor(MenuItem::action("Pausar", Pause)),
                in_editor(MenuItem::action("Parar", Stop)),
                MenuItem::separator(),
                in_editor(MenuItem::action("Contornar", StepOver)),
                in_editor(MenuItem::action("Intervir", StepInto)),
                in_editor(MenuItem::action("Sair do método", StepOut)),
                MenuItem::separator(),
                in_editor(MenuItem::action("Alternar ponto de interrupção", ToggleBreakpoint)),
                in_editor(MenuItem::action("Condição do ponto...", EditCondition)),
            ],
        ),
        menu(
            "Testar",
            vec![
                in_editor(MenuItem::action("Gerenciador de Testes", ShowTests)),
                in_editor(MenuItem::action("Executar todos os testes", RunTests)),
            ],
        ),
        menu(
            "Ferramentas",
            vec![
                in_editor(MenuItem::action("Pacotes NuGet", ManagePackages)),
                in_editor(MenuItem::action("Novo terminal", NewTerminal)),
                in_editor(MenuItem::action("Enviar requisição HTTP", SendRequest)),
            ],
        ),
    ];
    GlobalState::global_mut(cx).set_app_menus(menus.into_iter().map(Menu::owned).collect());
}
