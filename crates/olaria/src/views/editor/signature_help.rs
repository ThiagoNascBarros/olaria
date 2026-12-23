//! "Informações de Parâmetro": the signature of the call being typed, above its line, with the
//! current parameter in bold (OLARIA-041).

use std::rc::Rc;

use anyhow::Result;
use gpui_kit::{
    Anchor, AnyElement, App, Context, Div, FontWeight, HighlightStyle, InteractiveElement as _,
    IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled as _, StyledText,
    Task, TestSupportExt as _, anchored,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Rope,
        v_flex,
    },
    deferred, div, point,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::language::signature::SignatureHelp;

use super::DocumentPanel;
use crate::{
    actions::{CloseParameterInfo, NextOverload, PreviousOverload, ShowParameterInfo},
    assets::AppIcon,
    theme::{ui, ui_px},
};

/// Characters that start a list of arguments or move to the next one.
const TRIGGERS: [char; 4] = ['(', ',', '[', '<'];
/// Room for the popup above the line; with less, it goes below.
const HEIGHT_ABOVE: f32 = 96.;

/// Who knows the signatures, like Roslyn for C#.
pub trait SignatureSource {
    /// `None` when it cannot answer now; an empty answer means there is no call at `offset`.
    fn signature_help(
        &self,
        text: &Rope,
        offset: usize,
        cx: &mut App,
    ) -> Option<Task<Result<Option<SignatureHelp>>>>;
}

struct Shown {
    help: SignatureHelp,
    /// Where the popup is: the cursor when the call was first seen.
    at: usize,
    /// The user picked the overload with the arrows.
    chosen: bool,
}

pub struct SignatureState {
    source: Option<Rc<dyn SignatureSource>>,
    shown: Option<Shown>,
    /// Bytes of the text before the last edit, to tell typing from deleting.
    length: usize,
    lookup: Task<()>,
}

impl SignatureState {
    pub fn new(length: usize) -> Self {
        Self { source: None, shown: None, length, lookup: Task::ready(()) }
    }
}

impl DocumentPanel {
    pub fn set_signature_source(&mut self, source: Option<Rc<dyn SignatureSource>>) {
        self.signature.source = source;
    }

    pub fn signature_help(&self) -> Option<&SignatureHelp> {
        self.signature.shown.as_ref().map(|shown| &shown.help)
    }

    pub(super) fn signature_after_edit(&mut self, cx: &mut Context<Self>) {
        let (length, typed) = {
            let editor = self.editor.read(cx);
            let (text, cursor) = (editor.text(), editor.cursor());
            // The triggers are one byte long: inside a longer letter there is nothing to see.
            let typed = cursor > 0
                && text.is_char_boundary(cursor - 1)
                && text.slice(cursor - 1..cursor).to_string().ends_with(TRIGGERS);
            (text.len(), typed)
        };
        let grew = length > std::mem::replace(&mut self.signature.length, length);
        if self.signature.shown.is_some() || (grew && typed) {
            self.ask_signature(cx);
        }
    }

    pub(super) fn signature_after_move(&mut self, cx: &mut Context<Self>) {
        if self.signature.shown.is_some() {
            self.ask_signature(cx);
        }
    }

    fn ask_signature(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.signature.source.clone() else { return };
        self.signature.lookup = cx.spawn(async move |this, cx| {
            let asked = this.update(cx, |this, cx| {
                let editor = this.editor.read(cx);
                let (text, cursor) = (editor.text().clone(), editor.cursor());
                Some((source.signature_help(&text, cursor, cx)?, cursor))
            });
            let Some((task, cursor)) = asked.ok().flatten() else { return };
            let found = task.await.ok().flatten();
            this.update(cx, |this, cx| this.show_signature(found, cursor, cx)).ok();
        });
    }

    fn show_signature(
        &mut self,
        found: Option<SignatureHelp>,
        cursor: usize,
        cx: &mut Context<Self>,
    ) {
        let before = self.signature.shown.take();
        self.signature.shown = found.map(|mut help| match before {
            Some(before) if before.help.is_same_call(&help) => {
                if before.chosen {
                    help.selected = before.help.selected;
                }
                Shown { help, ..before }
            }
            _ => Shown { help, at: cursor, chosen: false },
        });
        cx.notify();
    }

    pub(super) fn close_signature(&mut self, cx: &mut Context<Self>) {
        self.signature.lookup = Task::ready(());
        if self.signature.shown.take().is_some() {
            cx.notify();
        }
    }

    fn step_overload(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(shown) = &mut self.signature.shown {
            shown.help.step(forward);
            shown.chosen = true;
            cx.notify();
        }
    }

    /// Names for the key bindings: the arrows change the overload only while there is one to
    /// change to and the completion list, which also takes them, is closed.
    pub(super) fn signature_key_context(&self, cx: &App) -> &'static str {
        if self.editor.read(cx).completion_menu_state().open {
            return "";
        }
        match self.signature_help() {
            Some(help) if help.signatures.len() > 1 => "SignatureHelp Overloads",
            Some(_) => "SignatureHelp",
            None => "",
        }
    }

    pub(super) fn on_signature_actions(&self, element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(|this, _: &ShowParameterInfo, _, cx| this.ask_signature(cx)))
            .on_action(cx.listener(|this, _: &CloseParameterInfo, _, cx| this.close_signature(cx)))
            .on_action(cx.listener(|this, _: &NextOverload, _, cx| this.step_overload(true, cx)))
            .on_action(
                cx.listener(|this, _: &PreviousOverload, _, cx| this.step_overload(false, cx)),
            )
    }

    pub(super) fn render_signature(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = self.signature.shown.as_ref()?;
        let editor = self.editor.read(cx);
        let at = shown.at.min(editor.text().len());
        let line = editor.range_to_bounds(&(at..at))?;
        let above = line.top() - editor.input_bounds().top() > ui_px(HEIGHT_ABOVE, cx);
        let (anchor, y) = match above {
            true => (Anchor::BottomLeft, line.top() - px(4.)),
            false => (Anchor::TopLeft, line.bottom() + px(4.)),
        };
        let popup = self.render_overload(&shown.help, cx);
        let element = deferred(
            anchored()
                .anchor(anchor)
                .position(point(line.left(), y))
                .snap_to_window_with_margin(px(8.))
                .child(popup),
        )
        .with_priority(1);
        Some(element.into_any_element())
    }

    fn render_overload(&self, help: &SignatureHelp, cx: &mut Context<Self>) -> impl IntoElement {
        let signature = help.current();
        let count = help.signatures.len();
        let place = format!("{} de {count}", help.selected + 1);
        let bold = HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() };
        let label = StyledText::new(signature.label.clone())
            .with_highlights(signature.active.clone().map(|range| (range, bold)));
        let step = |id: &'static str, icon, name: &'static str, forward| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(icon).size(ui(12.)))
                .accessibility_label(name)
                .on_click(cx.listener(move |this, _, _, cx| this.step_overload(forward, cx)))
        };
        v_flex()
            .id("signature-help")
            .aria_label(format!("Informações de Parâmetro, {place}: {}", signature.label))
            .test_support()
            .occlude()
            .max_w(ui(560.))
            .px_2()
            .py_1p5()
            .gap_1()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .shadow_md()
            .text_size(ui(12.))
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .when(count > 1, |row| {
                        row.child(
                            h_flex()
                                .flex_none()
                                .text_color(cx.theme().muted_foreground)
                                .child(step(
                                    "previous-overload",
                                    AppIcon::ArrowUp,
                                    "Sobrecarga anterior",
                                    false,
                                ))
                                .child(place.clone())
                                .child(step(
                                    "next-overload",
                                    AppIcon::ArrowDown,
                                    "Próxima sobrecarga",
                                    true,
                                )),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .font_family(cx.theme().mono_font_family.clone())
                            .child(label),
                    ),
            )
            .children(signature.documentation.clone().map(|text| div().child(text)))
            .children(signature.parameter.clone().map(|(name, text)| {
                h_flex()
                    .items_start()
                    .gap_1()
                    .child(div().flex_none().font_semibold().child(format!("{name}:")))
                    .child(div().min_w_0().child(text))
            }))
    }
}
