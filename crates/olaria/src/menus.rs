//! What each menu shows.

use std::rc::Rc;

use gpui_kit::{Action, App, Hsla, SharedString, component::ActiveTheme as _, component::input};
use olaria_core::config::settings::{AutoSave, CloseButton, Settings, TabPlacement, ThemeChoice};

use crate::{
    actions::*,
    assets::AppIcon,
    theme::{APP_SCALES, EDITOR_ZOOMS, accents},
    views::menu_bar::{Entry, MenuDefinition},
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
    pub runs_outside: bool,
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
    let run_in = |icon, label, outside| {
        choice(icon, gray, label, Box::new(RunOutside(outside)), state.runs_outside == outside)
    };

    let menus = [
        vec![
            any(AppIcon::DocumentAdd, clay, "Novo projeto...", Box::new(NewProject)),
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
            item(AppIcon::Dismiss, gray, "Fechar aba", Box::new(CloseDocument)),
            item(AppIcon::Folder, gray, "Fechar solução", Box::new(CloseSolution)),
            line(),
            any(AppIcon::Exit, gray, "Sair", Box::new(Quit)),
        ],
        vec![
            any(AppIcon::Undo, gray, "Desfazer", Box::new(input::Undo)),
            any(AppIcon::Redo, gray, "Refazer", Box::new(input::Redo)),
            line(),
            any(AppIcon::Cut, gray, "Recortar", Box::new(input::Cut)),
            any(AppIcon::Copy, gray, "Copiar", Box::new(input::Copy)),
            any(AppIcon::Paste, gray, "Colar", Box::new(input::Paste)),
            any(AppIcon::SelectAll, gray, "Selecionar tudo", Box::new(input::SelectAll)),
            line(),
            any(AppIcon::Search, blue, "Localizar", Box::new(input::Search)),
            item(AppIcon::DocumentSearch, blue, "Localizar em arquivos", Box::new(FindInFiles)),
            item(AppIcon::Document, blue, "Ir para arquivo...", Box::new(GoToFile)),
            line(),
            item(AppIcon::Enter, teal, "Ir para definição", Box::new(input::GoToDefinition)),
            item(AppIcon::Link, teal, "Localizar referências", Box::new(FindReferences)),
            item(AppIcon::Rename, teal, "Renomear símbolo...", Box::new(RenameSymbol)),
            item(AppIcon::Lightbulb, amber, "Ações rápidas", Box::new(input::ToggleCodeActions)),
            item(AppIcon::Format, teal, "Formatar documento", Box::new(FormatDocument)),
        ],
        vec![
            item(AppIcon::Layer, teal, "Gerenciador de soluções", Box::new(ToggleExplorer)),
            item(AppIcon::DocumentText, gray, "Saída", Box::new(ToggleOutput)),
            item(AppIcon::Error, red, "Lista de erros", Box::new(ShowProblems)),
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
            item(AppIcon::Clock, gray, "Histórico", Box::new(ShowHistory)),
        ],
        vec![
            item(AppIcon::Wrench, blue, "Compilar solução", Box::new(Build)),
            item(AppIcon::Refresh, blue, "Recompilar tudo", Box::new(Rebuild)),
            item(AppIcon::Broom, gray, "Limpar", Box::new(Clean)),
        ],
        vec![
            item(AppIcon::Play, green, "Iniciar ou continuar", Box::new(Debug)),
            item(AppIcon::PlayCircle, green, "Iniciar sem depurar", Box::new(Run)),
            item(AppIcon::Fire, clay, "Iniciar com Hot Reload", Box::new(Watch)),
            item(AppIcon::Pause, blue, "Pausar", Box::new(Pause)),
            item(AppIcon::Stop, red, "Parar", Box::new(Stop)),
            line(),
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
            line(),
            item(AppIcon::Record, red, "Alternar ponto de interrupção", Box::new(ToggleBreakpoint)),
            item(AppIcon::Filter, red, "Condição do ponto...", Box::new(EditCondition)),
        ],
        vec![
            item(AppIcon::Beaker, blue, "Gerenciador de Testes", Box::new(ShowTests)),
            item(AppIcon::Play, green, "Executar todos os testes", Box::new(RunTests)),
        ],
        vec![
            item(AppIcon::Cube, clay, "Pacotes NuGet", Box::new(ManagePackages)),
            item(AppIcon::Console, gray, "Novo terminal", Box::new(NewTerminal)),
            item(AppIcon::Send, blue, "Enviar requisição HTTP", Box::new(SendRequest)),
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
