//! What the merge editor shows.

use gpui_kit::{
    AnyElement, App, Bounds, Context, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, canvas,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::Editor,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::vcs::git::MergeSide;

use super::{Asking, Body, CURRENT, GitEvent, INCOMING, MergePanel, RESULT, Text, pane};
use crate::{
    actions::{NextConflict, PreviousConflict},
    assets::AppIcon,
    theme::{code_size, editor_background, ui, ui_px},
};

/// The strip with the boxes, at the left of each editor.
const STRIP: f32 = 28.;

/// `1 conflito restante`.
fn remaining(count: usize) -> String {
    match count {
        0 => "Nenhum conflito restante".to_owned(),
        1 => "1 conflito restante".to_owned(),
        count => format!("{count} conflitos restantes"),
    }
}

fn strip(id: &'static str, color: Hsla, text: String, cx: &App) -> gpui_kit::Div {
    h_flex()
        .flex_none()
        .px_3()
        .py_1p5()
        .gap_2()
        .bg(color.opacity(0.14))
        .border_b_1()
        .border_color(cx.theme().border)
        .child(Icon::new(AppIcon::Warning).flex_none().text_color(color))
        .child(div().id(id).aria_label(text.clone()).flex_1().min_w_0().child(text).test_support())
}

impl MergePanel {
    fn render_bar(&self, text: &Text, cx: &mut Context<Self>) -> AnyElement {
        let count = remaining(text.merge.pending());
        let has_conflicts = text.merge.conflicts().next().is_some();
        let accept_all = |id: &'static str, label: &'static str, side| {
            Button::new(id)
                .outline()
                .small()
                .label(label)
                .tooltip("Em todos os conflitos do arquivo")
                .disabled(!has_conflicts)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change(window, cx, |merge| merge.pick_all(side));
                }))
        };
        let step = |id: &'static str, icon, label: &'static str, keys: &'static str, next| {
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::new(icon))
                .tooltip(format!("{label} ({keys})"))
                .accessibility_label(label)
                .disabled(!has_conflicts)
                .on_click(cx.listener(move |this, _, _, cx| this.step(next, cx)))
        };
        h_flex()
            .flex_none()
            .px_3()
            .py_1p5()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .id("remaining-conflicts")
                    .aria_label(count.clone())
                    .font_semibold()
                    .child(count)
                    .test_support(),
            )
            .child(step("previous-conflict", AppIcon::ArrowUp, "Conflito anterior", "Alt+↑", false))
            .child(step("next-conflict", AppIcon::ArrowDown, "Próximo conflito", "Alt+↓", true))
            .child(accept_all("accept-incoming", "Aceitar Entrada", MergeSide::Incoming))
            .child(accept_all("accept-current", "Aceitar Atual", MergeSide::Current))
            .child(
                Checkbox::new("ignore-space")
                    .label("Ignorar espaços")
                    .checked(text.ignore_space)
                    .on_click(cx.listener(|this, checked: &bool, window, cx| {
                        this.set_ignore_space(*checked, cx);
                        this.change(window, cx, |_| {});
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("accept-merge")
                    .primary()
                    .small()
                    .label("Aceitar Mesclagem")
                    .tooltip("Salva o resultado e prepara o arquivo")
                    .on_click(cx.listener(|this, _, _, cx| this.accept(false, cx))),
            )
            .into_any_element()
    }

    fn render_question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let go_back = Button::new("keep-merging").outline().small().label("Voltar").on_click(
            cx.listener(|this, _, _, cx| {
                this.asking = None;
                cx.notify();
            }),
        );
        let question = match self.asking? {
            Asking::Save => {
                let count = self.merge().map_or(0, |merge| merge.pending());
                let what = match count {
                    1 => {
                        "Falta 1 conflito. Ele fica marcado no arquivo, que não é preparado.".into()
                    }
                    count => format!(
                        "Faltam {count} conflitos. Eles ficam marcados no arquivo, que não é \
                         preparado."
                    ),
                };
                strip("merge-question", cx.theme().warning, what, cx).child(go_back).child(
                    Button::new("save-marked")
                        .primary()
                        .small()
                        .label("Salvar assim mesmo")
                        .on_click(cx.listener(|this, _, _, cx| this.accept(true, cx))),
                )
            }
            Asking::Close => {
                let what = "O que foi resolvido aqui ainda não foi aceito e será perdido.".into();
                let path = self.path.clone();
                strip("merge-question", cx.theme().danger, what, cx).child(go_back).child(
                    Button::new("lose-merge")
                        .danger()
                        .small()
                        .label("Fechar sem aceitar")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(GitEvent::CloseMerge(path.clone()));
                        })),
                )
            }
        };
        Some(question.into_any_element())
    }

    /// The boxes of the conflicts, beside their lines.
    fn render_boxes(&self, text: &Text, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &text.panes[index];
        // The rows are known from the last drawing: if this one moves them, draw again.
        let (panel, used, corner) = (cx.entity(), pane.rows(cx), pane.corner.clone());
        let known_corner = corner.get();
        let check = canvas(
            move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                corner.set(Some(bounds.origin));
                let rows = panel.read(cx).text().and_then(|text| text.panes[index].rows(cx));
                if rows != used || known_corner != corner.get() {
                    window.on_next_frame(move |_, cx| panel.update(cx, |_, cx| cx.notify()));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let line = pane.editor.read(cx).line_height();
        let mut boxes = Vec::new();
        for (number, (at, region)) in text.merge.conflicts().enumerate() {
            let (lines, height) = (pane::lines_of(region, index), pane::region_height(region));
            let place = (known_corner, pane.top_of(&lines, height, cx), line);
            let (Some(corner), Some(top), Some(line)) = place else { continue };
            let number = number + 1;
            let (label, checked, side) = match index {
                INCOMING => {
                    let picked = region.picks.contains(&MergeSide::Incoming);
                    (format!("Entrada no conflito {number}"), picked, Some(MergeSide::Incoming))
                }
                CURRENT => {
                    let picked = region.picks.contains(&MergeSide::Current);
                    (format!("Atual no conflito {number}"), picked, Some(MergeSide::Current))
                }
                _ => (format!("Conflito {number} resolvido"), !region.is_pending(), None),
            };
            let tooltip = match side {
                Some(_) => "Usar estas linhas. Marcar os dois lados combina, na ordem dos cliques",
                None => "Aceitar o resultado como está",
            };
            boxes.push(
                h_flex()
                    .absolute()
                    .top(top - corner.y)
                    .left_0()
                    .w_full()
                    .h(line)
                    .justify_center()
                    .child(
                        Checkbox::new(SharedString::from(format!("conflict-{index}-{at}")))
                            .accessibility_label(label)
                            .tooltip(tooltip)
                            .checked(checked)
                            .on_click(cx.listener(move |this, _: &bool, window, cx| match side {
                                Some(side) => this.toggle(at, side, window, cx),
                                None => this.change(window, cx, |merge| merge.toggle_by_hand(at)),
                            })),
                    ),
            );
        }
        div()
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .w(ui_px(STRIP, cx))
            .overflow_hidden()
            .child(check)
            .children(boxes)
            .into_any_element()
    }

    fn render_pane(
        &self,
        text: &Text,
        index: usize,
        title: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .h(ui(28.))
                    .px_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().secondary)
                    .child(
                        div()
                            .id(SharedString::from(format!("merge-title-{index}")))
                            .aria_label(title.clone())
                            .min_w_0()
                            .truncate()
                            .font_semibold()
                            .child(title)
                            .test_support(),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .pl(ui_px(STRIP, cx))
                    .child(
                        Editor::new(&text.panes[index].editor)
                            .h_full()
                            .readonly(index != RESULT)
                            .text_size(code_size(cx))
                            .border_color(cx.theme().border),
                    )
                    .child(self.render_boxes(text, index, cx)),
            )
            .into_any_element()
    }

    /// Nothing to join line by line: the choice is of the whole file.
    fn render_choice(&self, cx: &mut Context<Self>) -> AnyElement {
        let name = self.name();
        let button = |id: &'static str, label: &'static str, event: GitEvent| {
            Button::new(id)
                .outline()
                .small()
                .label(label)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(event.clone())))
        };
        let path = self.path.clone();
        let warning = cx.theme().warning;
        let take = |side| GitEvent::TakeSide(path.clone(), side);
        match self.body {
            Body::Missing(side) => {
                let (gone, changed) = match side {
                    MergeSide::Incoming => (&self.names.incoming, &self.names.current),
                    MergeSide::Current => (&self.names.current, &self.names.incoming),
                };
                let what = format!("{name} não existe em {gone}, mas foi alterado em {changed}.");
                strip("merge-choice", warning, what, cx)
                    .child(button("keep-file", "Manter arquivo", GitEvent::KeepFile(path.clone())))
                    .child(
                        button(
                            "delete-file",
                            "Excluir arquivo",
                            GitEvent::DeleteFile(path.clone()),
                        )
                        .danger(),
                    )
                    .into_any_element()
            }
            _ => strip(
                "merge-choice",
                warning,
                format!("{name} não pode ser juntado linha a linha."),
                cx,
            )
            .child(button("take-incoming", "Usar a Entrada", take(MergeSide::Incoming)))
            .child(button("take-current", "Usar a Atual", take(MergeSide::Current)))
            .into_any_element(),
        }
    }
}

impl Render for MergePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .key_context("MergeEditor")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &NextConflict, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &PreviousConflict, _, cx| this.step(false, cx)))
            .map(|panel| match self.text() {
                Some(text) => {
                    let incoming = format!("Entrada: {}", self.names.incoming);
                    let current = format!("Atual: {}", self.names.current);
                    panel
                        .child(self.render_bar(text, cx))
                        .children(self.render_question(cx))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_h_0()
                                .items_stretch()
                                .child(self.render_pane(text, INCOMING, incoming, cx))
                                .child(div().flex_none().w(gpui_kit::px(1.)).bg(border))
                                .child(self.render_pane(text, CURRENT, current, cx)),
                        )
                        .child(self.render_pane(text, RESULT, "Resultado".to_owned(), cx))
                }
                None => panel.child(self.render_choice(cx)),
            })
    }
}
