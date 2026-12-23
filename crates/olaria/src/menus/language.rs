//! Ferramentas › Opções do editor › the submenus of C#, with the texts of Visual Studio's
//! Options › Editor de Texto › C# › Avançado (OLARIA-041).

use gpui_kit::Hsla;
use olaria_core::language::{
    lens::{LensKind, LensOptions},
    options::{AnalysisScope, HintDisplay, HintKind, InlayHintOptions},
};

use crate::{
    actions::{LanguageOption, SetLanguageOption},
    assets::AppIcon,
    views::menu_bar::Entry,
};

const PARAMETERS: [(&str, HintKind); 7] = [
    ("Nomes de parâmetro para literais", HintKind::LiteralParameters),
    ("Nomes de parâmetro para expressões \"new\"", HintKind::ObjectCreationParameters),
    ("Nomes de parâmetro para indexadores", HintKind::IndexerParameters),
    ("Nomes de parâmetro para todo o resto", HintKind::OtherParameters),
    ("Suprimir quando os nomes só diferem pelo sufixo", HintKind::SuppressDifferOnlyBySuffix),
    ("Suprimir quando o nome diz a intenção do método", HintKind::SuppressMatchMethodIntent),
    ("Suprimir quando o argumento tem o nome do parâmetro", HintKind::SuppressMatchArgumentName),
];

const TYPES: [(&str, HintKind); 4] = [
    ("Tipos de variáveis com \"var\"", HintKind::VariableTypes),
    ("Tipos de parâmetros de lambdas", HintKind::LambdaParameterTypes),
    ("Tipos de \"new()\" implícito", HintKind::ImplicitObjectCreation),
    ("Tipos de expressões de coleção", HintKind::CollectionExpressions),
];

fn item(gray: Hsla, label: &str, option: LanguageOption, checked: bool) -> Entry {
    Entry::Item {
        icon: AppIcon::Info,
        color: gray,
        label: label.to_owned().into(),
        action: Box::new(SetLanguageOption(option)),
        checked,
        disabled: false,
    }
}

/// "C#: CodeLens", with the texts of Options › Todas as Linguagens › CodeLens.
pub fn code_lens_entries(options: &LensOptions, gray: Hsla) -> Vec<Entry> {
    let kind = |(label, kind): (&str, LensKind)| {
        item(gray, label, LanguageOption::Lens(kind), *options.clone().kind_mut(kind))
    };
    let mut entries = vec![kind(("Habilitar CodeLens", LensKind::Enabled)), Entry::Separator];
    entries.extend(
        [
            ("Mostrar referências", LensKind::References),
            ("Mostrar estado dos testes", LensKind::Tests),
            ("Mostrar autor", LensKind::Author),
            ("Mostrar alterações", LensKind::Changes),
        ]
        .map(kind),
    );
    entries
}

/// "C#: escopo da análise em segundo plano".
pub fn analysis_entries(current: AnalysisScope, gray: Hsla) -> Vec<Entry> {
    let scopes = [
        ("Documentos abertos", AnalysisScope::OpenDocuments),
        ("Solução inteira", AnalysisScope::Solution),
    ];
    let entry =
        |(label, scope)| item(gray, label, LanguageOption::Analysis(scope), scope == current);
    scopes.map(entry).into()
}

pub fn inlay_hint_entries(hints: &InlayHintOptions, gray: Hsla) -> Vec<Entry> {
    let show = |label: &str, display: HintDisplay| {
        item(gray, label, LanguageOption::Hints(display), hints.display == display)
    };
    let kind = |(label, kind): (&str, HintKind)| {
        item(gray, label, LanguageOption::Hint(kind), *hints.clone().kind_mut(kind))
    };
    let mut entries = vec![
        show("Mostrar sempre", HintDisplay::Always),
        show("Mostrar ao segurar Alt+F1", HintDisplay::WhilePressed),
        show("Não mostrar", HintDisplay::Never),
        Entry::Separator,
    ];
    entries.extend(PARAMETERS.map(kind));
    entries.push(Entry::Separator);
    entries.extend(TYPES.map(kind));
    entries
}
