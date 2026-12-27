//! What each menu shows.

mod language;

use std::rc::Rc;

use gpui_kit::{Action, App, Hsla, SharedString, component::ActiveTheme as _, component::input};
use olaria_core::{
    config::settings::{
        AutoSave, CloseButton, MapWidth, ScrollbarMode, Settings, TabPlacement, ThemeChoice,
    },
    language::{cleanup::CleanupOptions, refactoring::Refactoring},
};

use crate::{
    actions::*,
    assets::AppIcon,
    theme::{APP_SCALES, EDITOR_ZOOMS, accents},
    views::{
        editor::DebugPanelKind,
        menu_bar::{Entry, MenuDefinition},
    },
};

pub const NAMES: [&str; 9] = [
    "Arquivo",
    "Editar",
    "Exibir",
    "Git",
    "Compilar",
    "Depurar",
    "Testar",
    "Ferramentas",
    "Janela",
];

/// What changes in the menus depending on the situation.
#[derive(Debug, Clone, Default)]
pub struct MenuState {
    /// Whether the editor is on screen. Without it, anything acting on a solution is disabled.
    pub has_editor: bool,
    pub settings: Settings,
    /// What Editar › Refatorar can do at the selection.
    pub refactorings: Vec<Refactoring>,
    pub runs_outside: bool,
    /// Whether the tab with the focus wraps lines.
    pub word_wrap: bool,
    /// Whether the tab with the focus has outlining on (Ctrl+M, Ctrl+P turns it off).
    pub outlining: bool,
    pub is_debugging: bool,
    /// The calls of the line where the program is stopped.
    pub calls: Vec<String>,
    /// The program "Reanexar" goes back to.
    pub attached: Option<String>,
    /// Whether a build, restore or test run is in progress: "Cancelar" works.
    pub is_building: bool,
    /// Name of the project "Compilar <Projeto>" acts on.
    pub project: Option<String>,
    /// The `.playlist` and `.runsettings` files of the solution, for the menu Testar.
    pub playlists: Vec<std::path::PathBuf>,
    pub run_settings: Vec<std::path::PathBuf>,
}

/// Editar › Avançado, in the order of Visual Studio's Edit › Advanced.
fn advanced(
    item: &impl Fn(AppIcon, Hsla, &str, Box<dyn Action>) -> Entry,
    enabled: bool,
    gray: Hsla,
    blue: Hsla,
    teal: Hsla,
) -> Vec<Entry> {
    let chord = |icon, color, label: &str, keys: &str, chord| Entry::Chord {
        icon,
        color,
        label: label.to_owned().into(),
        keys: keys.to_owned().into(),
        action: Box::new(MenuChord(chord)),
        disabled: !enabled,
    };
    vec![
        item(AppIcon::Copy, gray, "Duplicar", Box::new(DuplicateSelection)),
        item(AppIcon::ArrowUp, gray, "Mover linhas para cima", Box::new(MoveLinesUp)),
        item(AppIcon::ArrowDown, gray, "Mover linhas para baixo", Box::new(MoveLinesDown)),
        item(AppIcon::Delete, gray, "Excluir linha", Box::new(DeleteLines)),
        item(AppIcon::Cut, gray, "Recortar linha", Box::new(CutLines)),
        item(AppIcon::Add, gray, "Abrir linha acima", Box::new(OpenLineAbove)),
        item(AppIcon::Add, gray, "Abrir linha abaixo", Box::new(OpenLineBelow)),
        chord(
            AppIcon::NumberedList,
            gray,
            "Juntar linhas",
            "Shift+Alt+L, Shift+Alt+J",
            Chord::JoinLines,
        ),
        Entry::Separator,
        item(AppIcon::Format, blue, "Colocar em maiúsculas", Box::new(MakeUppercase)),
        item(AppIcon::Format, blue, "Colocar em minúsculas", Box::new(MakeLowercase)),
        Entry::Separator,
        chord(AppIcon::Code, teal, "Comentar seleção", "Ctrl+K, Ctrl+C", Chord::Comment),
        chord(
            AppIcon::Code,
            teal,
            "Remover comentário da seleção",
            "Ctrl+K, Ctrl+U",
            Chord::Uncomment,
        ),
        chord(
            AppIcon::Code,
            teal,
            "Alternar comentário de linha",
            "Ctrl+K, Ctrl+/",
            Chord::ToggleLineComment,
        ),
        item(AppIcon::Braces, teal, "Alternar comentário de bloco", Box::new(ToggleBlockComment)),
    ]
}

/// Editar › Vários cursores, like Visual Studio's Edit › Multiple Carets.
fn carets(
    item: &impl Fn(AppIcon, Hsla, &str, Box<dyn Action>) -> Entry,
    enabled: bool,
    blue: Hsla,
) -> Vec<Entry> {
    let chord = |icon, color, label: &str, keys: &str, chord| Entry::Chord {
        icon,
        color,
        label: label.to_owned().into(),
        keys: keys.to_owned().into(),
        action: Box::new(MenuChord(chord)),
        disabled: !enabled,
    };
    vec![
        item(
            AppIcon::Add,
            blue,
            "Inserir cursor na próxima ocorrência",
            Box::new(InsertNextMatchingCaret),
        ),
        item(
            AppIcon::SelectAll,
            blue,
            "Inserir cursores em todas as ocorrências",
            Box::new(InsertCaretsAtAllMatching),
        ),
        chord(
            AppIcon::ArrowRight,
            blue,
            "Pular para a próxima ocorrência",
            "Ctrl+K, Ctrl+D",
            Chord::SkipMatch,
        ),
        item(
            AppIcon::Subtract,
            blue,
            "Remover o último cursor",
            Box::new(RemoveLastSecondaryCaret),
        ),
    ]
}

/// Editar › Estrutura de Tópicos, in the order of Visual Studio's Edit › Outlining.
fn outlining(enabled: bool, outlining: bool, blue: Hsla) -> Vec<Entry> {
    let chord = |label: &str, keys: &str, chord| Entry::Chord {
        icon: AppIcon::Braces,
        color: blue,
        label: label.to_owned().into(),
        keys: keys.to_owned().into(),
        action: Box::new(MenuChord(chord)),
        disabled: !enabled,
    };
    let stop = match outlining {
        true => "Parar estrutura de tópicos",
        false => "Iniciar estrutura de tópicos automática",
    };
    vec![
        chord("Alternar expansão da estrutura", "Ctrl+M, Ctrl+M", Chord::ToggleOutliningExpansion),
        chord("Alternar toda a estrutura de tópicos", "Ctrl+M, Ctrl+L", Chord::ToggleAllOutlining),
        chord("Parar de ocultar atual", "Ctrl+M, Ctrl+U", Chord::StopHidingCurrent),
        chord(stop, "Ctrl+M, Ctrl+P", Chord::StopOutlining),
        chord("Recolher até definições", "Ctrl+M, Ctrl+O", Chord::CollapseToDefinitions),
        chord("Ocultar seleção", "Ctrl+M, Ctrl+H", Chord::HideSelection),
        chord("Recolher região atual", "Ctrl+M, Ctrl+S", Chord::CollapseCurrent),
        chord("Expandir região atual", "Ctrl+M, Ctrl+E", Chord::ExpandCurrent),
    ]
}

/// Editar › Indicadores (OLARIA-037), in Visual Studio's order. Their shortcuts are chords.
fn bookmarks(enabled: bool, blue: Hsla) -> Vec<Entry> {
    let chord = |icon, label: &str, keys: &str, chord| Entry::Chord {
        icon,
        color: blue,
        label: label.to_owned().into(),
        keys: keys.to_owned().into(),
        action: Box::new(MenuChord(chord)),
        disabled: !enabled,
    };
    let mark = AppIcon::Bookmark;
    vec![
        chord(mark, "Alternar indicador", "Ctrl+K, Ctrl+K", Chord::ToggleBookmark),
        chord(
            AppIcon::ArrowPrevious,
            "Indicador anterior",
            "Ctrl+K, Ctrl+P",
            Chord::PreviousBookmark,
        ),
        chord(AppIcon::ArrowNext, "Próximo indicador", "Ctrl+K, Ctrl+N", Chord::NextBookmark),
        chord(
            mark,
            "Indicador anterior na pasta",
            "Ctrl+Shift+K, Ctrl+Shift+P",
            Chord::PreviousBookmarkInFolder,
        ),
        chord(
            mark,
            "Próximo indicador na pasta",
            "Ctrl+Shift+K, Ctrl+Shift+N",
            Chord::NextBookmarkInFolder,
        ),
        chord(AppIcon::Delete, "Limpar indicadores", "Ctrl+K, Ctrl+L", Chord::ClearBookmarks),
        chord(AppIcon::Bookmarks, "Janela Indicadores", "Ctrl+K, Ctrl+W", Chord::ShowBookmarks),
    ]
}

/// Editar › Navegar pelo código: from a symbol to the ones it is related to.
fn code_navigation(enabled: bool, teal: Hsla) -> Vec<Entry> {
    let item = |icon, label: &str, action| entry(icon, teal, label, action, !enabled, false);
    vec![
        item(AppIcon::PlugConnected, "Ir para Implementação", Box::new(GoToImplementation)),
        item(AppIcon::ArrowUp, "Ir para Base", Box::new(GoToBase)),
        item(AppIcon::Box, "Ir para Definição de Tipo", Box::new(GoToTypeDefinition)),
        Entry::Separator,
        Entry::Chord {
            icon: AppIcon::Branches,
            color: teal,
            label: "Exibir Hierarquia de Chamadas".into(),
            keys: "Ctrl+K, Ctrl+T".into(),
            action: Box::new(MenuChord(Chord::CallHierarchy)),
            disabled: !enabled,
        },
        item(AppIcon::Branch, "Exibir Hierarquia de Tipos", Box::new(ShowTypeHierarchy)),
    ]
}

/// Editar › Limpeza de Código (OLARIA-044), the same as the broom at the bottom of the editor.
fn cleanup(options: &CleanupOptions, enabled: bool, color: Hsla) -> Vec<Entry> {
    let active = options.active.min(1);
    let mut entries = vec![Entry::Chord {
        icon: AppIcon::Broom,
        color,
        label: format!("Executar (Perfil {})", active + 1).into(),
        keys: "Ctrl+K, Ctrl+E".into(),
        action: Box::new(MenuChord(Chord::Cleanup)),
        disabled: !enabled,
    }];
    entries.push(Entry::Separator);
    for (index, label) in ["Usar o Perfil 1", "Usar o Perfil 2"].into_iter().enumerate() {
        let action = Box::new(UseCleanupProfile(index));
        entries.push(entry(AppIcon::Broom, color, label, action, false, index == active));
    }
    entries.push(Entry::Separator);
    let save = "Executar o Perfil 1 ao salvar";
    entries.push(entry(
        AppIcon::Broom,
        color,
        save,
        Box::new(CleanupOnSave),
        false,
        options.on_save,
    ));
    let configure = "Configurar Limpeza de Código...";
    entries.push(entry(
        AppIcon::Settings,
        color,
        configure,
        Box::new(ConfigureCleanup),
        false,
        false,
    ));
    entries
}

/// Editar › Refatorar. What the server does not offer for the selection is disabled.
fn refactor(enabled: &[Refactoring], teal: Hsla) -> Vec<Entry> {
    use Refactoring::*;
    let item = |refactoring: Refactoring| {
        let disabled = !enabled.contains(&refactoring);
        let keys = match refactoring {
            ExtractMethod => "Ctrl+R, Ctrl+M",
            ExtractInterface => "Ctrl+R, Ctrl+I",
            EncapsulateField => "Ctrl+R, Ctrl+E",
            _ => {
                let action = Box::new(Refactor(refactoring));
                return entry(
                    AppIcon::Lightbulb,
                    teal,
                    refactoring.label(),
                    action,
                    disabled,
                    false,
                );
            }
        };
        Entry::Chord {
            icon: AppIcon::Lightbulb,
            color: teal,
            label: refactoring.label().into(),
            keys: keys.into(),
            action: Box::new(MenuChord(Chord::Refactor(refactoring))),
            disabled,
        }
    };
    vec![
        item(ExtractMethod),
        item(ExtractInterface),
        item(EncapsulateField),
        Entry::Separator,
        item(IntroduceLocal),
        item(IntroduceConstant),
        Entry::Separator,
        item(MoveType),
        item(SyncNamespace),
    ]
}

/// Editar › IntelliSense: what the server knows, and the snippet commands with chord shortcuts.
fn intellisense(enabled: bool, teal: Hsla) -> Vec<Entry> {
    let chord = |label: &str, keys: &str, chord| Entry::Chord {
        icon: AppIcon::Snippet,
        color: teal,
        label: label.to_owned().into(),
        keys: keys.to_owned().into(),
        action: Box::new(MenuChord(chord)),
        disabled: !enabled,
    };
    vec![
        Entry::Chord {
            icon: AppIcon::Info,
            color: teal,
            label: "Informações Rápidas".into(),
            keys: "Ctrl+K, Ctrl+I".into(),
            action: Box::new(MenuChord(Chord::QuickInfo)),
            disabled: !enabled,
        },
        Entry::Item {
            icon: AppIcon::Info,
            color: teal,
            label: "Informações de Parâmetro".into(),
            action: Box::new(ShowParameterInfo),
            checked: false,
            disabled: !enabled,
        },
        Entry::Separator,
        chord("Inserir trecho...", "Ctrl+K, Ctrl+X", Chord::InsertSnippet),
        chord("Envolver com...", "Ctrl+K, Ctrl+S", Chord::SurroundWith),
    ]
}

pub fn definitions(state: &MenuState, cx: &App) -> Vec<MenuDefinition> {
    let colors = accents(cx);
    let (clay, amber, blue, teal, green) =
        (colors.clay, colors.amber, colors.blue, colors.teal, colors.olive);
    let (gray, red) = (cx.theme().muted_foreground, cx.theme().danger);
    let any = |icon, color, label: &str, action| entry(icon, color, label, action, false, false);
    let item = |icon, color, label: &str, action| {
        entry(icon, color, label, action, !state.has_editor, false)
    };
    let choice = |icon, color, label: &str, action, checked| {
        entry(icon, color, label, action, false, checked)
    };
    let submenu = |icon, color, label: String, entries| Entry::Submenu {
        icon,
        color,
        label: label.into(),
        entries: Rc::new(entries),
    };
    let line = || Entry::Separator;
    let settings = &state.settings;

    let auto_save = |label, value| {
        choice(
            AppIcon::SaveSync,
            green,
            label,
            Box::new(SetAutoSave(value)),
            settings.auto_save == value,
        )
    };
    let theme = |icon, color, label, action, value| {
        choice(icon, color, label, action, settings.theme == value)
    };
    let percent = |values: &[u16], current: u16, action: fn(u16) -> Box<dyn Action>| {
        let mut entries: Vec<_> = values
            .iter()
            .map(|value| {
                let label = format!("{value}%");
                choice(AppIcon::Scale, gray, &label, action(*value), current == *value)
            })
            .collect();
        entries.push(Entry::Separator);
        entries
    };
    let mut zoom =
        percent(&EDITOR_ZOOMS, settings.editor_zoom, |value| Box::new(SetEditorZoom(value)));
    zoom.extend([
        any(AppIcon::ZoomIn, blue, "Aumentar (Ctrl+roda do mouse)", Box::new(ZoomEditorIn)),
        any(AppIcon::ZoomOut, blue, "Diminuir (Ctrl+roda do mouse)", Box::new(ZoomEditorOut)),
    ]);
    let mut scale = percent(&APP_SCALES, settings.app_scale, |value| Box::new(SetAppScale(value)));
    scale.extend([
        any(AppIcon::ZoomIn, blue, "Aumentar", Box::new(IncreaseScale)),
        any(AppIcon::ZoomOut, blue, "Diminuir", Box::new(DecreaseScale)),
        any(AppIcon::Refresh, gray, "Voltar a 100%", Box::new(ResetScale)),
    ]);
    let tabs = &settings.tabs;
    let tab_option = |label, option, checked| {
        choice(AppIcon::Tabs, gray, label, Box::new(SetTabOption(option)), checked)
    };
    let placement =
        |label, value| tab_option(label, TabOption::Placement(value), tabs.placement == value);
    let tab_options = vec![
        placement("Abas em cima", TabPlacement::Top),
        placement("Abas à esquerda", TabPlacement::Left),
        placement("Abas à direita", TabPlacement::Right),
        Entry::Separator,
        tab_option("Mostrar abas em várias linhas", TabOption::MultiRow, tabs.multi_row),
        tab_option("Abas fixadas em linha separada", TabOption::PinnedRow, tabs.pinned_row),
        tab_option("Colorir abas por projeto", TabOption::ColorByProject, tabs.color_by_project),
        tab_option(
            "Botão fechar só ao passar o mouse",
            TabOption::CloseOnHover,
            tabs.close_button == CloseButton::OnHover,
        ),
        tab_option("Inserir abas novas à esquerda", TabOption::InsertLeft, tabs.insert_left),
        tab_option("Permitir aba de visualização", TabOption::Preview, tabs.preview),
    ];
    let editor = &settings.editor.all;
    let option = |icon, color, label: &str, action, checked| {
        entry(icon, color, label, action, false, checked)
    };
    let guide = |column: usize| {
        let label = format!("Guia na coluna {column}");
        let checked = editor.column_guides.contains(&column);
        option(AppIcon::Ruler, gray, &label, Box::new(ToggleColumnGuide(column)), checked)
    };
    let display = vec![
        entry(
            AppIcon::TextWrap,
            blue,
            "Quebra automática de linha",
            Box::new(ToggleWordWrap),
            !state.has_editor,
            state.word_wrap,
        ),
        option(
            AppIcon::Whitespace,
            gray,
            "Exibir espaço em branco (Ctrl+R, Ctrl+W)",
            Box::new(SetShowWhitespace(!editor.show_whitespace)),
            editor.show_whitespace,
        ),
        line(),
        item(AppIcon::Braces, amber, "Ir para o par", Box::new(GoToMatchingBrace)),
        item(AppIcon::ArrowDown, gray, "Próxima referência", Box::new(NextReference)),
        item(AppIcon::ArrowUp, gray, "Referência anterior", Box::new(PreviousReference)),
    ];
    // Until the Options screen exists, the editor options live in Ferramentas.
    let editor_options = vec![
        submenu(
            AppIcon::Info,
            teal,
            "C#: dicas embutidas".into(),
            language::inlay_hint_entries(&state.settings.language.inlay_hints, gray),
        ),
        submenu(
            AppIcon::Info,
            teal,
            "C#: CodeLens".into(),
            language::code_lens_entries(&state.settings.language.code_lens, gray),
        ),
        submenu(
            AppIcon::Error,
            red,
            "C#: escopo da análise em segundo plano".into(),
            language::analysis_entries(state.settings.language.analysis, gray),
        ),
        option(
            AppIcon::Braces,
            teal,
            "C#: cores semânticas",
            Box::new(SetLanguageOption(LanguageOption::SemanticColors)),
            state.settings.language.semantic_colors,
        ),
        option(
            AppIcon::Lightbulb,
            teal,
            "C#: sempre visualizar refatorações em vários arquivos",
            Box::new(SetLanguageOption(LanguageOption::PreviewRefactorings)),
            state.settings.language.preview_refactorings,
        ),
        option(
            AppIcon::Library,
            teal,
            "C#: habilitar navegação para fontes descompiladas",
            Box::new(SetLanguageOption(LanguageOption::DecompiledSources)),
            state.settings.language.decompiled_sources,
        ),
        option(
            AppIcon::Library,
            teal,
            "C#: habilitar navegação para Source Link e fontes embutidas",
            Box::new(SetLanguageOption(LanguageOption::PackageSources)),
            state.settings.language.package_sources,
        ),
        line(),
        option(
            AppIcon::TextWrap,
            blue,
            "Quebra automática de linha em novas abas",
            Box::new(ToggleDefaultWordWrap),
            editor.word_wrap,
        ),
        option(
            AppIcon::TextWrap,
            gray,
            "Mostrar glifos de quebra visual",
            Box::new(ToggleWrapGlyphs),
            editor.wrap_glyphs,
        ),
        option(
            AppIcon::Whitespace,
            red,
            "Mostrar só espaços no fim da linha",
            Box::new(ToggleTrailingWhitespace),
            editor.highlight_trailing_whitespace,
        ),
        option(
            AppIcon::Braces,
            blue,
            "Rolagem fixa",
            Box::new(ToggleStickyScroll),
            editor.sticky_scroll,
        ),
        option(
            AppIcon::Braces,
            gray,
            "Recolher #regions ao abrir arquivo",
            Box::new(ToggleCollapseRegionsOnOpen),
            editor.collapse_regions_on_open,
        ),
        option(
            AppIcon::Braces,
            gray,
            "Recolher usings ao abrir",
            Box::new(ToggleCollapseUsingsOnOpen),
            editor.collapse_usings_on_open,
        ),
        line(),
        option(
            AppIcon::Braces,
            amber,
            "Colorização de pares de chaves",
            Box::new(ToggleBracketColors),
            editor.bracket_colors,
        ),
        option(
            AppIcon::BracesCheckmark,
            amber,
            "Realçar par correspondente",
            Box::new(ToggleBracketMatch),
            editor.bracket_match,
        ),
        option(
            AppIcon::Highlight,
            gray,
            "Realçar referências ao símbolo sob o cursor",
            Box::new(ToggleReferenceHighlight),
            editor.highlight_references,
        ),
        line(),
        guide(80),
        guide(100),
        guide(120),
        line(),
        submenu(AppIcon::Map, blue, "Barra de rolagem".into(), scrollbar_entries(state, gray)),
    ];
    let run_in = |icon, label, outside| {
        choice(icon, gray, label, Box::new(RunOutside(outside)), state.runs_outside == outside)
    };

    let repository = |label: &str| Entry::Chord {
        icon: AppIcon::History,
        color: clay,
        label: label.to_owned().into(),
        keys: "Ctrl+0, Ctrl+R".into(),
        action: Box::new(MenuChord(Chord::GitRepository)),
        disabled: !state.has_editor,
    };

    let menus = [
        vec![
            any(AppIcon::DocumentAdd, clay, "Novo projeto...", Box::new(NewProject)),
            any(AppIcon::CloudArrowDown, blue, "Clonar repositório...", Box::new(CloneRepository)),
            any(
                AppIcon::DocumentFolder,
                amber,
                "Abrir projeto ou solução...",
                Box::new(OpenProject),
            ),
            any(AppIcon::FolderOpen, amber, "Abrir pasta...", Box::new(OpenFolder)),
            line(),
            item(AppIcon::Save, blue, "Salvar", Box::new(Save)),
            item(AppIcon::SaveAll, blue, "Salvar tudo", Box::new(SaveAll)),
            submenu(
                AppIcon::SaveSync,
                green,
                "Salvar automaticamente".into(),
                vec![
                    auto_save("Depois de parar de digitar", AutoSave::AfterDelay),
                    auto_save("Ao trocar de aba ou de janela", AutoSave::OnLeave),
                    auto_save("Desligado", AutoSave::Off),
                ],
            ),
            line(),
            item(AppIcon::Person, gray, "Configurações de Conta...", Box::new(ShowAccounts)),
            line(),
            item(AppIcon::Dismiss, gray, "Fechar aba", Box::new(CloseDocument)),
            item(AppIcon::Folder, gray, "Fechar solução", Box::new(CloseSolution)),
            line(),
            any(AppIcon::Exit, gray, "Sair", Box::new(Quit)),
        ],
        vec![
            any(AppIcon::Undo, gray, "Desfazer", Box::new(input::Undo)),
            any(AppIcon::Redo, gray, "Refazer", Box::new(input::Redo)),
            line(),
            any(AppIcon::Cut, gray, "Recortar", Box::new(CutSelectionOrLine)),
            any(AppIcon::Copy, gray, "Copiar", Box::new(input::Copy)),
            any(AppIcon::Paste, gray, "Colar", Box::new(PasteSelectionOrLines)),
            any(AppIcon::SelectAll, gray, "Selecionar tudo", Box::new(input::SelectAll)),
            line(),
            any(AppIcon::Search, blue, "Localizar", Box::new(input::Search)),
            any(AppIcon::ReplaceNext, blue, "Substituir", Box::new(input::Replace)),
            item(AppIcon::DocumentSearch, blue, "Localizar em arquivos", Box::new(FindInFiles)),
            item(AppIcon::ReplaceAll, blue, "Substituir em arquivos", Box::new(ReplaceInFiles)),
            item(
                AppIcon::Undo,
                gray,
                "Desfazer substituição em arquivos",
                Box::new(UndoReplaceInFiles),
            ),
            item(AppIcon::Search, blue, "Ir para Tudo...", Box::new(crate::actions::GoToAll)),
            item(AppIcon::Document, blue, "Ir para arquivo...", Box::new(GoToFile)),
            item(AppIcon::NumberRow, blue, "Ir para linha...", Box::new(crate::actions::GoToLine)),
            item(
                AppIcon::ArrowLeft,
                gray,
                "Navegar para trás",
                Box::new(crate::actions::NavigateBackward),
            ),
            item(
                AppIcon::ArrowRight,
                gray,
                "Navegar para frente",
                Box::new(crate::actions::NavigateForward),
            ),
            line(),
            submenu(
                AppIcon::Code,
                teal,
                "Avançado".into(),
                advanced(&item, state.has_editor, gray, blue, teal)
                    .into_iter()
                    .chain(std::iter::once(line()))
                    .chain(display)
                    .collect(),
            ),
            submenu(
                AppIcon::SelectAll,
                blue,
                "Vários cursores".into(),
                carets(&item, state.has_editor, blue),
            ),
            submenu(
                AppIcon::Braces,
                blue,
                "Estrutura de tópicos".into(),
                outlining(state.has_editor, state.outlining, blue),
            ),
            submenu(
                AppIcon::Bookmark,
                blue,
                "Indicadores".into(),
                bookmarks(state.has_editor, blue),
            ),
            line(),
            item(AppIcon::Enter, teal, "Ir para definição", Box::new(input::GoToDefinition)),
            item(AppIcon::Eye, teal, "Espiar definição", Box::new(PeekDefinition)),
            submenu(
                AppIcon::Enter,
                teal,
                "Navegar pelo código".into(),
                code_navigation(state.has_editor, teal),
            ),
            item(AppIcon::Link, teal, "Localizar referências", Box::new(FindReferences)),
            item(AppIcon::Rename, teal, "Renomear símbolo", Box::new(RenameSymbol)),
            submenu(
                AppIcon::Lightbulb,
                teal,
                "Refatorar".into(),
                refactor(&state.refactorings, teal),
            ),
            item(AppIcon::Lightbulb, amber, "Ações rápidas", Box::new(input::ToggleCodeActions)),
            item(AppIcon::Format, teal, "Formatar documento", Box::new(FormatDocument)),
            submenu(
                AppIcon::Broom,
                teal,
                "Limpeza de Código".into(),
                cleanup(&state.settings.language.cleanup, state.has_editor, teal),
            ),
            line(),
            submenu(
                AppIcon::Snippet,
                teal,
                "IntelliSense".into(),
                intellisense(state.has_editor, teal),
            ),
            item(
                AppIcon::ClipboardRing,
                gray,
                "Histórico da área de transferência",
                Box::new(PasteFromClipboardRing),
            ),
        ],
        vec![
            item(AppIcon::Layer, teal, "Gerenciador de soluções", Box::new(ToggleExplorer)),
            item(
                AppIcon::Search,
                teal,
                "Pesquisar no Gerenciador de soluções",
                Box::new(ExplorerSearch),
            ),
            entry(
                AppIcon::Sync,
                teal,
                "Acompanhar item ativo",
                Box::new(ToggleTrackActive),
                false,
                settings.track_active,
            ),
            item(AppIcon::Box, teal, "Exibição de Classes", Box::new(ShowClassView)),
            item(AppIcon::Library, clay, "Pesquisador de Objetos", Box::new(ShowObjectBrowser)),
            item(
                AppIcon::Globe,
                blue,
                "Gerenciador de Pontos de Extremidade",
                Box::new(crate::actions::ShowEndpoints),
            ),
            item(AppIcon::Box, blue, "Contêineres", Box::new(crate::actions::ShowContainers)),
            item(AppIcon::DocumentText, gray, "Saída", Box::new(ToggleOutput)),
            item(AppIcon::Error, red, "Lista de erros", Box::new(ShowProblems)),
            Entry::Chord {
                icon: AppIcon::TaskList,
                color: blue,
                label: "Lista de Tarefas".into(),
                keys: "Ctrl+\\, Ctrl+T".into(),
                action: Box::new(MenuChord(Chord::ShowTaskList)),
                disabled: false,
            },
            Entry::Chord {
                icon: AppIcon::Bookmarks,
                color: blue,
                label: "Indicadores".into(),
                keys: "Ctrl+K, Ctrl+W".into(),
                action: Box::new(MenuChord(Chord::ShowBookmarks)),
                disabled: false,
            },
            repository("Repositório Git"),
            item(
                AppIcon::BranchRequest,
                clay,
                "Pull Requests do GitHub",
                Box::new(ShowPullRequests),
            ),
            line(),
            submenu(
                AppIcon::ZoomIn,
                blue,
                format!("Zoom do editor: {}%", settings.editor_zoom),
                zoom,
            ),
            submenu(
                AppIcon::Scale,
                blue,
                format!("Escala do aplicativo: {}%", settings.app_scale),
                scale,
            ),
            line(),
            theme(
                AppIcon::Desktop,
                gray,
                "Tema do sistema",
                Box::new(UseSystemTheme),
                ThemeChoice::System,
            ),
            theme(AppIcon::Sun, amber, "Tema claro", Box::new(UseLightTheme), ThemeChoice::Light),
            theme(AppIcon::Moon, blue, "Tema escuro", Box::new(UseDarkTheme), ThemeChoice::Dark),
        ],
        vec![
            item(AppIcon::Branch, clay, "Alterações", Box::new(ShowGit)),
            repository("Repositório Git"),
            item(
                AppIcon::BranchRequest,
                clay,
                "Pull Requests do GitHub",
                Box::new(ShowPullRequests),
            ),
            line(),
            item(AppIcon::CloudArrowDown, blue, "Buscar", Box::new(GitFetch)),
            item(AppIcon::ArrowDown, blue, "Receber", Box::new(GitPull)),
            item(AppIcon::ArrowUp, blue, "Enviar", Box::new(GitPush)),
            item(AppIcon::ArrowUpDown, blue, "Sincronizar", Box::new(GitSync)),
            line(),
            any(AppIcon::CloudArrowDown, blue, "Clonar repositório...", Box::new(CloneRepository)),
            item(AppIcon::Settings, gray, "Configurações do Git", Box::new(ShowGitSettings)),
            line(),
            Entry::Chord {
                icon: AppIcon::PersonHistory,
                color: clay,
                label: "Blame (Anotar)".into(),
                keys: "Ctrl+0, Ctrl+A".into(),
                action: Box::new(MenuChord(Chord::Blame)),
                disabled: !state.has_editor,
            },
            item(AppIcon::History, clay, "Histórico do arquivo", Box::new(ShowFileHistory)),
            item(
                AppIcon::Compare,
                teal,
                "Comparar com Não Modificado",
                Box::new(CompareWithUnmodified),
            ),
            line(),
            item(AppIcon::ArrowDown, blue, "Próxima alteração", Box::new(NextChange)),
            item(AppIcon::ArrowUp, blue, "Alteração anterior", Box::new(PreviousChange)),
        ],
        build_menu(state, &item, blue, gray, red),
        vec![
            item(AppIcon::Play, green, "Iniciar ou continuar", Box::new(Debug)),
            item(AppIcon::PlayCircle, green, "Iniciar sem depurar", Box::new(Run)),
            item(AppIcon::Fire, clay, "Recarga Dinâmica", Box::new(Watch)),
            entry(
                AppIcon::Pause,
                blue,
                "Interromper tudo",
                Box::new(Pause),
                !state.is_debugging,
                false,
            ),
            item(AppIcon::Stop, red, "Parar", Box::new(Stop)),
            line(),
            item(
                AppIcon::PlugConnected,
                blue,
                "Anexar ao Processo...",
                Box::new(crate::actions::AttachToProcess),
            ),
            entry(
                AppIcon::PlugConnected,
                blue,
                &match &state.attached {
                    Some(name) => format!("Reanexar a {name}"),
                    None => "Reanexar ao Processo".to_owned(),
                },
                Box::new(crate::actions::ReattachToProcess),
                state.attached.is_none(),
                false,
            ),
            entry(
                AppIcon::PlugDisconnected,
                gray,
                "Desanexar Tudo",
                Box::new(crate::actions::DetachAll),
                !state.is_debugging,
                false,
            ),
            line(),
            item(
                AppIcon::TopSpeed,
                clay,
                "Criador de Perfil de Desempenho...",
                Box::new(crate::actions::ShowProfiler),
            ),
            entry(
                AppIcon::Settings,
                gray,
                &match &state.project {
                    Some(name) => format!("Propriedades de Depuração de {name}"),
                    None => "Propriedades de Depuração".to_owned(),
                },
                Box::new(crate::actions::ShowLaunchProfiles),
                !state.has_editor || state.project.is_none(),
                false,
            ),
            submenu(
                AppIcon::Console,
                gray,
                "Executar em".into(),
                vec![
                    run_in(AppIcon::PanelBottom, "Terminal da Olaria", false),
                    run_in(AppIcon::Console, "Terminal do Linux", true),
                ],
            ),
            line(),
            item(AppIcon::StepOver, blue, "Contornar", Box::new(StepOver)),
            item(AppIcon::StepInto, blue, "Intervir", Box::new(StepInto)),
            item(AppIcon::StepOut, blue, "Sair do método", Box::new(StepOut)),
            submenu(
                AppIcon::StepInto,
                blue,
                "Entrar em específico".into(),
                step_targets(&state.calls, blue),
            ),
            item(
                AppIcon::RunTo,
                green,
                "Executar até o cursor",
                Box::new(crate::actions::RunToCursor),
            ),
            item(
                AppIcon::RunTo,
                green,
                "Forçar execução até o cursor",
                Box::new(crate::actions::ForceRunToCursor),
            ),
            submenu(
                AppIcon::Settings,
                gray,
                "Opções de depuração".into(),
                debug_options(settings.debugger, gray),
            ),
            line(),
            item(AppIcon::Record, red, "Alternar ponto de interrupção", Box::new(ToggleBreakpoint)),
            chord(
                AppIcon::Filter,
                red,
                "Condições e ações do ponto...",
                "Alt+F9, C",
                Chord::BreakpointCondition,
                !state.has_editor,
            ),
            item(
                AppIcon::BreakpointDisabled,
                red,
                "Habilitar ou desabilitar ponto",
                Box::new(crate::actions::ToggleBreakpointEnabled),
            ),
            chord(
                AppIcon::Record,
                red,
                "Novo ponto de interrupção de função...",
                "Ctrl+K, B",
                Chord::FunctionBreakpoint,
                !state.has_editor,
            ),
            item(
                AppIcon::Delete,
                gray,
                "Excluir todos os pontos",
                Box::new(crate::actions::DeleteAllBreakpoints),
            ),
            item(AppIcon::Eye, blue, "Inspeção Rápida", Box::new(crate::actions::QuickWatch)),
            line(),
            submenu(AppIcon::PanelBottom, gray, "Janelas".into(), debug_windows(state, blue, red)),
        ],
        vec![
            chord(
                AppIcon::Beaker,
                blue,
                "Gerenciador de Testes",
                "Ctrl+E, T",
                Chord::TestExplorer,
                false,
            ),
            line(),
            chord(
                AppIcon::Play,
                green,
                "Executar todos os testes",
                "Ctrl+R, A",
                Chord::RunAllTests,
                false,
            ),
            chord(
                AppIcon::Refresh,
                red,
                "Executar os testes com falha",
                "Ctrl+R, F",
                Chord::RunFailedTests,
                false,
            ),
            chord(
                AppIcon::History,
                gray,
                "Repetir a última execução",
                "Ctrl+R, L",
                Chord::RunLastTests,
                false,
            ),
            line(),
            entry(
                AppIcon::Highlight,
                blue,
                "Analisar Cobertura de Código para Todos os Testes",
                Box::new(crate::actions::AnalyzeCoverage),
                !state.has_editor,
                false,
            ),
            submenu(
                AppIcon::TextBulletList,
                gray,
                "Abrir lista de reprodução".into(),
                playlist_entries(state, gray),
            ),
            line(),
            submenu(
                AppIcon::DocumentSettings,
                gray,
                "Configurar Configurações de Execução".into(),
                run_settings_entries(state, gray),
            ),
            entry(
                AppIcon::Wrench,
                blue,
                "Executar testes após compilar",
                Box::new(crate::actions::ToggleRunTestsAfterBuild),
                false,
                state.settings.tests.run_after_build,
            ),
        ],
        vec![
            item(AppIcon::Cube, clay, "Pacotes NuGet", Box::new(ManagePackages)),
            item(
                AppIcon::Cube,
                clay,
                "Pacotes NuGet da solução...",
                Box::new(ManageSolutionPackages),
            ),
            item(AppIcon::Console, gray, "Novo terminal", Box::new(NewTerminal)),
            Entry::Chord {
                icon: AppIcon::SnippetManager,
                color: teal,
                label: "Gerenciador de trechos de código...".into(),
                keys: "Ctrl+K, Ctrl+B".into(),
                action: Box::new(MenuChord(Chord::SnippetManager)),
                disabled: false,
            },
            item(AppIcon::Send, blue, "Enviar requisição HTTP", Box::new(SendRequest)),
            line(),
            submenu(AppIcon::DocumentSettings, gray, "Opções do editor".into(), editor_options),
        ],
        vec![
            item(AppIcon::WindowNew, teal, "Nova Janela", Box::new(NewWindow)),
            item(AppIcon::SplitHorizontal, teal, "Dividir", Box::new(SplitDocument)),
            line(),
            item(
                AppIcon::SplitVertical,
                blue,
                "Novo Grupo de Guias Vertical",
                Box::new(NewVerticalGroup),
            ),
            item(
                AppIcon::SplitHorizontal,
                blue,
                "Novo Grupo de Guias Horizontal",
                Box::new(NewHorizontalGroup),
            ),
            item(
                AppIcon::ArrowNext,
                blue,
                "Mover para o próximo grupo de guias",
                Box::new(MoveToNextGroup),
            ),
            item(
                AppIcon::ArrowPrevious,
                blue,
                "Mover para o grupo de guias anterior",
                Box::new(MoveToPreviousGroup),
            ),
            line(),
            item(AppIcon::Pin, clay, "Fixar ou desafixar aba", Box::new(TogglePinTab)),
            item(AppIcon::Document, gray, "Promover aba de visualização", Box::new(PromotePreview)),
            item(AppIcon::ArrowRight, gray, "Próxima aba", Box::new(NextTab)),
            item(AppIcon::ArrowLeft, gray, "Aba anterior", Box::new(PreviousTab)),
            item(AppIcon::Dismiss, gray, "Fechar todos os documentos", Box::new(CloseAllDocuments)),
            line(),
            submenu(AppIcon::Tabs, gray, "Abas e janelas".into(), tab_options),
        ],
    ];
    NAMES.into_iter().zip(menus).map(|(name, entries)| MenuDefinition { name, entries }).collect()
}

fn entry(
    icon: AppIcon,
    color: Hsla,
    label: &str,
    action: Box<dyn Action>,
    disabled: bool,
    checked: bool,
) -> Entry {
    let label = SharedString::from(label.to_owned());
    Entry::Item { icon, color, label, action, disabled, checked }
}

fn chord(
    icon: AppIcon,
    color: Hsla,
    label: &str,
    keys: &str,
    chord: Chord,
    disabled: bool,
) -> Entry {
    Entry::Chord {
        icon,
        color,
        label: SharedString::from(label.to_owned()),
        keys: SharedString::from(keys.to_owned()),
        action: Box::new(MenuChord(chord)),
        disabled,
    }
}

/// Compilar, in the order of Visual Studio's Build menu.
fn build_menu(
    state: &MenuState,
    item: &impl Fn(AppIcon, Hsla, &str, Box<dyn Action>) -> Entry,
    blue: Hsla,
    gray: Hsla,
    red: Hsla,
) -> Vec<Entry> {
    use olaria_core::dotnet::commands::Verbosity;
    let options = state.settings.build;
    let project = state.project.as_deref();
    let of_project = |verb: &str| match project {
        Some(name) => format!("{verb} {name}"),
        None => format!("{verb} projeto"),
    };
    let verbosity = Verbosity::ALL
        .into_iter()
        .map(|it| {
            let action = Box::new(SetBuildVerbosity(it));
            entry(AppIcon::TextBulletList, gray, it.label(), action, false, options.verbosity == it)
        })
        .collect();
    let project_item = |icon, color, verb: &str, action: Box<dyn Action>| {
        entry(icon, color, &of_project(verb), action, !state.has_editor || project.is_none(), false)
    };
    vec![
        item(AppIcon::Wrench, blue, "Compilar solução", Box::new(Build)),
        item(AppIcon::Refresh, blue, "Recompilar solução", Box::new(Rebuild)),
        item(AppIcon::Broom, gray, "Limpar solução", Box::new(Clean)),
        Entry::Separator,
        project_item(AppIcon::Wrench, blue, "Compilar", Box::new(BuildProject)),
        project_item(AppIcon::Refresh, blue, "Recompilar", Box::new(RebuildProject)),
        project_item(AppIcon::Broom, gray, "Limpar", Box::new(CleanProject)),
        project_item(AppIcon::CloudArrowUp, blue, "Publicar", Box::new(PublishProject)),
        Entry::Separator,
        entry(AppIcon::Dismiss, red, "Cancelar", Box::new(CancelBuild), !state.is_building, false),
        Entry::Separator,
        Entry::Submenu {
            icon: AppIcon::TextBulletList,
            color: gray,
            label: "Verbosidade da saída do build".into(),
            entries: Rc::new(verbosity),
        },
        entry(
            AppIcon::Document,
            gray,
            "Gerar log binário (.binlog)",
            Box::new(ToggleBinaryLog),
            false,
            options.binlog,
        ),
        Entry::Separator,
        item(
            AppIcon::Settings,
            gray,
            "Gerenciador de Configurações...",
            Box::new(ConfigurationManager),
        ),
    ]
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Testar › Abrir lista de reprodução: the `.playlist` files of the solution.
fn playlist_entries(state: &MenuState, gray: Hsla) -> Vec<Entry> {
    if state.playlists.is_empty() {
        let action = Box::new(crate::actions::OpenPlaylist(Default::default()));
        return vec![entry(
            AppIcon::TextBulletList,
            gray,
            "Nenhuma lista na solução",
            action,
            true,
            false,
        )];
    }
    let open = |path: &std::path::PathBuf| {
        let action = Box::new(crate::actions::OpenPlaylist(path.clone()));
        entry(AppIcon::TextBulletList, gray, &file_name(path), action, false, false)
    };
    state.playlists.iter().map(open).collect()
}

/// Testar › Configurar Configurações de Execução: none, or one `.runsettings` of the solution.
fn run_settings_entries(state: &MenuState, gray: Hsla) -> Vec<Entry> {
    let chosen = state.settings.tests.run_settings.as_ref();
    let none = Box::new(crate::actions::UseRunSettings(None));
    let mut entries =
        vec![entry(AppIcon::DocumentSettings, gray, "Nenhuma", none, false, chosen.is_none())];
    entries.extend(state.run_settings.iter().map(|path| {
        let action = Box::new(crate::actions::UseRunSettings(Some(path.clone())));
        entry(
            AppIcon::DocumentSettings,
            gray,
            &file_name(path),
            action,
            false,
            chosen == Some(path),
        )
    }));
    entries
}

/// Depurar › Entrar em específico.
fn step_targets(calls: &[String], blue: Hsla) -> Vec<Entry> {
    let call = |(index, name): (usize, &String)| {
        let action = Box::new(crate::actions::StepIntoCall(index));
        entry(AppIcon::StepInto, blue, name, action, false, false)
    };
    if calls.is_empty() {
        let action = Box::new(crate::actions::StepIntoCall(0));
        return vec![entry(AppIcon::StepInto, blue, "Nenhuma chamada aqui", action, true, false)];
    }
    calls.iter().enumerate().map(call).collect()
}

/// Options › Depuração, as in Visual Studio.
fn debug_options(
    options: olaria_core::config::settings::DebuggerOptions,
    gray: Hsla,
) -> Vec<Entry> {
    let check = |label: &str, action: Box<dyn Action>, checked: bool| {
        entry(AppIcon::Settings, gray, label, action, false, checked)
    };
    vec![
        check(
            "Habilitar Apenas Meu Código",
            Box::new(crate::actions::ToggleJustMyCode),
            options.just_my_code,
        ),
        check(
            "Passar por cima de propriedades e operadores",
            Box::new(crate::actions::ToggleStepOverProperties),
            options.skip_properties,
        ),
        check(
            "Mostrar código externo na pilha",
            Box::new(crate::actions::ToggleExternalCode),
            options.show_external_code,
        ),
        check(
            "Recarga Dinâmica: aplicar ao salvar",
            Box::new(crate::actions::ToggleApplyOnSave),
            options.apply_on_save,
        ),
        check(
            "Habilitar Recarga Dinâmica no F5",
            Box::new(crate::actions::ToggleHotReload),
            options.hot_reload,
        ),
    ]
}

/// Depurar › Janelas.
fn debug_windows(state: &MenuState, blue: Hsla, red: Hsla) -> Vec<Entry> {
    use DebugPanelKind::{
        Autos, Breakpoints, CallStack, Immediate, Locals, Modules, Threads, Watch,
    };
    let disabled = !state.has_editor;
    let window = |icon, color, kind: DebugPanelKind| {
        let action = Box::new(crate::actions::ShowDebugWindow(kind));
        entry(icon, color, kind.label(), action, disabled, false)
    };
    let by_chord = |icon, kind: DebugPanelKind, keys| {
        chord(icon, blue, kind.label(), keys, Chord::DebugWindow(kind), disabled)
    };
    vec![
        window(AppIcon::Record, red, Breakpoints),
        window(AppIcon::Console, blue, Immediate),
        Entry::Separator,
        by_chord(AppIcon::Flash, Autos, "Ctrl+Alt+V, A"),
        by_chord(AppIcon::Braces, Locals, "Ctrl+Alt+V, L"),
        by_chord(AppIcon::Eye, Watch, "Ctrl+Alt+W, 1"),
        window(AppIcon::Layer, blue, CallStack),
        window(AppIcon::Flag, blue, Threads),
        chord(
            AppIcon::Organization,
            blue,
            "Pilhas paralelas",
            "Ctrl+Shift+D, S",
            Chord::ParallelStacks,
            disabled,
        ),
        Entry::Separator,
        window(AppIcon::Library, blue, Modules),
        Entry::Item {
            icon: AppIcon::DataTrending,
            color: blue,
            label: "Mostrar Ferramentas de Diagnóstico".into(),
            action: Box::new(crate::actions::ShowDiagnostics),
            disabled: false,
            checked: false,
        },
    ]
}

/// Options › Editor de Texto › Barras de rolagem, as in Visual Studio.
fn scrollbar_entries(state: &MenuState, gray: Hsla) -> Vec<Entry> {
    let scrollbar = state.settings.editor.all.scrollbar;
    let check = |label: &str, action: Box<dyn Action>, checked: bool| Entry::Item {
        icon: AppIcon::Map,
        color: gray,
        label: label.into(),
        action,
        checked,
        disabled: false,
    };
    let mode = |label: &str, mode: ScrollbarMode| {
        check(label, Box::new(SetScrollbarMode(mode)), scrollbar.mode == mode)
    };
    let width = |label: &str, width: MapWidth| {
        check(label, Box::new(SetMapWidth(width)), scrollbar.map_width == width)
    };
    vec![
        mode("Usar modo de barra", ScrollbarMode::Bar),
        mode("Usar modo de mapa", ScrollbarMode::Map),
        Entry::Separator,
        width("Largura do mapa: estreita", MapWidth::Narrow),
        width("Largura do mapa: média", MapWidth::Medium),
        width("Largura do mapa: larga", MapWidth::Wide),
        check(
            "Mostrar visualização ao passar o mouse",
            Box::new(ToggleMapPreview),
            scrollbar.map_preview,
        ),
        Entry::Separator,
        check("Mostrar alterações", Box::new(ToggleScrollbarChanges), scrollbar.show_changes),
        check("Mostrar erros e avisos", Box::new(ToggleScrollbarMarks), scrollbar.show_marks),
        check(
            "Mostrar pontos de interrupção",
            Box::new(ToggleScrollbarBreakpoints),
            scrollbar.show_breakpoints,
        ),
        check("Mostrar posição do cursor", Box::new(ToggleScrollbarCursor), scrollbar.show_cursor),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refactor_disables_what_is_not_offered() {
        let entries =
            refactor(&[Refactoring::ExtractMethod, Refactoring::MoveType], Hsla::default());
        let shown: Vec<_> = entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Item { label, disabled, .. } => Some((label.to_string(), !disabled)),
                Entry::Chord { label, disabled, .. } => Some((label.to_string(), !disabled)),
                _ => None,
            })
            .collect();
        assert_eq!(shown.len(), Refactoring::ALL.len());
        let enabled: Vec<_> = shown.iter().filter(|it| it.1).map(|it| it.0.as_str()).collect();
        assert_eq!(enabled, ["Extrair Método", "Mover Tipo para Arquivo Próprio"]);
    }
}
