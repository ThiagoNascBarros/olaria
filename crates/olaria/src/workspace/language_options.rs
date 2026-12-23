//! The C# options of Ferramentas › Opções do editor (OLARIA-041).

use gpui_kit::{Context, InteractiveElement};
use olaria_core::language::options::LanguageOptions;

use super::Workspace;
use crate::actions::{LanguageOption, SetLanguageOption};

impl Workspace {
    pub(super) fn language_option_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(cx.listener(|this, action: &SetLanguageOption, window, cx| {
            this.change_settings(|settings| change(&mut settings.language, action.0), window, cx);
        }))
    }
}

fn change(options: &mut LanguageOptions, option: LanguageOption) {
    match option {
        LanguageOption::SemanticColors => options.semantic_colors = !options.semantic_colors,
        LanguageOption::PreviewRefactorings => {
            options.preview_refactorings = !options.preview_refactorings;
        }
        LanguageOption::DecompiledSources => {
            options.decompiled_sources = !options.decompiled_sources;
        }
        LanguageOption::PackageSources => options.package_sources = !options.package_sources,
        LanguageOption::Lens(kind) => {
            let on = options.code_lens.kind_mut(kind);
            *on = !*on;
        }
        LanguageOption::Analysis(scope) => options.analysis = scope,
        LanguageOption::Hints(display) => options.inlay_hints.display = display,
        LanguageOption::Hint(kind) => {
            let on = options.inlay_hints.kind_mut(kind);
            *on = !*on;
        }
    }
}
