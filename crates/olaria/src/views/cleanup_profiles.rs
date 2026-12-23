//! "Configurar Limpeza de Código" (OLARIA-044): what each profile fixes, in two lists as in Visual
//! Studio. A dialog, since it is a multiple choice with OK and Cancel.

use std::rc::Rc;

use gpui_kit::{
    App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window,
    component::{
        ActiveTheme as _, Icon, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex, v_flex,
    },
    div,
};
use olaria_core::language::cleanup::{CleanupOptions, Fixer};

use crate::{assets::AppIcon, theme::ui};

pub struct CleanupProfiles {
    options: CleanupOptions,
    shown: usize,
}

impl CleanupProfiles {
    pub fn new(options: CleanupOptions) -> Self {
        let shown = options.active.min(1);
        Self { options, shown }
    }

    pub fn options(&self) -> &CleanupOptions {
        &self.options
    }

    fn toggle(&mut self, fixer: Fixer, cx: &mut Context<Self>) {
        let profile = &mut self.options.profiles[self.shown];
        match profile.contains(&fixer) {
            true => profile.retain(|it| *it != fixer),
            false => profile.push(fixer),
        }
        cx.notify();
    }

    fn render_list(&self, included: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let profile = &self.options.profiles[self.shown];
        let (title, action, icon) = match included {
            true => ("Correções incluídas", "Tirar", AppIcon::ArrowDown),
            false => ("Correções disponíveis", "Incluir", AppIcon::ArrowUp),
        };
        // Always in the order they run.
        let rows: Vec<_> = Fixer::ALL
            .into_iter()
            .filter(|fixer| profile.contains(fixer) == included)
            .map(|fixer| {
                h_flex()
                    .id(fixer.label())
                    .w_full()
                    .h(ui(28.))
                    .flex_none()
                    .px_2()
                    .rounded(ui(4.))
                    .hover(|row| row.bg(cx.theme().list_hover))
                    .child(div().flex_1().min_w_0().truncate().child(fixer.label()))
                    .child(
                        Button::new(("correcao", fixer as usize))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(icon).xsmall())
                            .label(action)
                            .accessibility_label(format!("{action}: {}", fixer.label()))
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle(fixer, cx))),
                    )
            })
            .collect();
        v_flex().flex_1().min_h_0().gap_1().child(div().font_semibold().child(title)).child(
            v_flex()
                .id(title)
                .flex_1()
                .min_h_0()
                .p_1()
                .border_1()
                .border_color(cx.theme().border)
                .rounded_md()
                .overflow_y_scroll()
                .children(rows),
        )
    }
}

impl Render for CleanupProfiles {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = [0, 1].map(|index| {
            Button::new(("perfil", index))
                .ghost()
                .small()
                .label(format!("Perfil {}", index + 1))
                .selected(self.shown == index)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.shown = index;
                    cx.notify();
                }))
        });
        let note = "As preferências, como a de 'var', vêm do .editorconfig. Sem ele, valem as do \
                    .NET, que prefere o tipo explícito a 'var'.";
        v_flex()
            .h(ui(480.))
            .gap_3()
            .text_sm()
            .child(h_flex().gap_1().children(tabs))
            .child(self.render_list(true, cx))
            .child(self.render_list(false, cx))
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(note))
    }
}

/// Opens the dialog; `on_ok` gets the profiles when the user confirms.
pub fn open(
    profiles: Entity<CleanupProfiles>,
    on_ok: impl Fn(CleanupOptions, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_ok = Rc::new(on_ok);
    window.open_dialog(cx, move |dialog, _, cx| {
        let (chosen, on_ok) = (profiles.clone(), on_ok.clone());
        let ok = Button::new("ok").primary().label("OK").on_click(move |_, window, cx| {
            let options = chosen.read(cx).options().clone();
            window.close_dialog(cx);
            on_ok(options, window, cx);
        });
        let cancel = Button::new("cancel")
            .outline()
            .label("Cancelar")
            .on_click(|_, window, cx| window.close_dialog(cx));
        dialog
            .w(crate::theme::ui_px(600., cx))
            .overlay_closable(false)
            .title("Configurar Limpeza de Código")
            .child(profiles.clone())
            .footer(DialogFooter::new().child(h_flex().gap_2().child(ok).child(cancel)))
    });
}
