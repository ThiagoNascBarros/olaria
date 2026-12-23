//! Ferramentas › Opções do editor › "C#: dicas embutidas", with the texts of Visual Studio's
//! Options › Editor de Texto › C# › Avançado (OLARIA-041).

use gpui_kit::Hsla;
use olaria_core::language::options::{HintDisplay, HintKind, InlayHintOptions};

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

pub fn inlay_hint_entries(hints: &InlayHintOptions, gray: Hsla) -> Vec<Entry> {
    let item = |label: &str, option: LanguageOption, checked: bool| Entry::Item {
        icon: AppIcon::Info,
        color: gray,
        label: label.to_owned().into(),
        action: Box::new(SetLanguageOption(option)),
        checked,
        disabled: false,
    };
    let show = |label: &str, display: HintDisplay| {
        item(label, LanguageOption::Hints(display), hints.display == display)
    };
    let kind = |(label, kind): (&str, HintKind)| {
        item(label, LanguageOption::Hint(kind), *hints.clone().kind_mut(kind))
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
