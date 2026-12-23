//! The button and the notices of "Recarga Dinâmica".

use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder as _,
};

use super::EditorView;
use crate::{
    actions::{RestartHotReload, ToggleApplyOnSave, ToggleHotReload, Watch},
    assets::AppIcon,
    theme::editor_background,
};

/// What the user needs to know about the last change, above the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotReloadNotice {
    NeedsRestart,
    /// Saved while the program was still starting, so it did not arrive.
    Missed,
    /// Changed while stopped in the middle of the code.
    NextCall,
}

impl HotReloadNotice {
    fn text(self) -> &'static str {
        match self {
            Self::NeedsRestart => "Esta alteração exige reiniciar o programa.",
            Self::Missed => {
                "A alteração foi salva antes de a Recarga Dinâmica ficar pronta. Reinicie o \
                 programa para usá-la."
            }
            Self::NextCall => {
                "Alteração aplicada. O método em execução termina com o código antigo; o novo vale \
                 na próxima chamada."
            }
        }
    }
}

impl EditorView {
    pub fn set_hot_notice(&mut self, notice: Option<HotReloadNotice>, cx: &mut Context<Self>) {
        self.hot_notice = notice;
        cx.notify();
    }

    pub(super) fn render_hot_reload(
        &self,
        can_start: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let debugger = self.debugger.read(cx);
        let options = debugger.options();
        let (is_hot, is_active) = (debugger.is_hot(), debugger.is_active());
        let hint = match is_active {
            true => "Aplicar as alterações ao programa (Alt+F10)",
            false => "Iniciar com Recarga Dinâmica (Alt+F10)",
        };
        h_flex()
            .child(
                Button::new("watch")
                    .small()
                    .ghost()
                    .icon(Icon::new(AppIcon::Fire).text_color(cx.theme().primary))
                    .tooltip(hint)
                    .accessibility_label("Recarga Dinâmica")
                    .disabled(if is_active { !is_hot } else { !can_start })
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Watch), cx)),
            )
            .child(
                Button::new("watch-options")
                    .small()
                    .ghost()
                    .tooltip("Opções da Recarga Dinâmica")
                    .accessibility_label("Opções da Recarga Dinâmica")
                    .dropdown_caret(true)
                    .dropdown_menu(move |menu, _, _| {
                        menu.item(
                            PopupMenuItem::new("Aplicar agora")
                                .disabled(!is_hot)
                                .action(Box::new(Watch)),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("Aplicar ao salvar")
                                .checked(options.apply_on_save)
                                .action(Box::new(ToggleApplyOnSave)),
                        )
                        .item(
                            PopupMenuItem::new("Habilitar Recarga Dinâmica no F5")
                                .checked(options.hot_reload)
                                .action(Box::new(ToggleHotReload)),
                        )
                    }),
            )
    }

    pub(super) fn render_hot_notice(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let notice = self.hot_notice?;
        let needs_restart = notice != HotReloadNotice::NextCall;
        let (icon, color) = match needs_restart {
            true => (AppIcon::Warning, cx.theme().warning),
            false => (AppIcon::Info, cx.theme().info),
        };
        let close = if needs_restart { "Continuar editando" } else { "Entendi" };
        Some(
            h_flex()
                .id("hot-reload-notice")
                .aria_label(notice.text())
                .flex_none()
                .px_3()
                .py_1p5()
                .gap_2()
                .bg(editor_background(cx).blend(color.opacity(0.16)))
                .border_y_1()
                .border_color(cx.theme().border)
                .child(Icon::new(icon).text_color(color))
                .child(div().flex_1().min_w_0().child(notice.text()))
                .when(needs_restart, |strip| {
                    let restart = Button::new("restart-hot-reload").small().primary();
                    strip.child(restart.label("Reiniciar").on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(RestartHotReload), cx);
                    }))
                })
                .child(
                    Button::new("close-hot-reload")
                        .small()
                        .outline()
                        .label(close)
                        .on_click(cx.listener(|this, _, _, cx| this.set_hot_notice(None, cx))),
                )
                .test_support(),
        )
    }
}
