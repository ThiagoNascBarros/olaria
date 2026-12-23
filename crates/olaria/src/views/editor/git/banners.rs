//! What the Git panel says on top (OLARIA-057): changes in the way of a checkout, and a merge or a
//! rebase that stopped halfway.

use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    div,
};
use olaria_core::vcs::git::{Checkout, InTheWay, Operation, OperationKind, Status};

use super::{DiffSource, GitEvent, GitPanel};
use crate::assets::AppIcon;

/// A checkout that would lose changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    pub target: Checkout,
    pub files: Vec<std::path::PathBuf>,
}

/// What waits for a second click, because it loses work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Losing {
    Changes,
    Operation,
}

/// The files, up to three of them by name.
fn names(files: &[std::path::PathBuf]) -> String {
    let names = files
        .iter()
        .map(|file| file.file_name().unwrap_or(file.as_os_str()).to_string_lossy().into_owned());
    let mut shown: Vec<_> = names.take(3).collect();
    if let Some(more @ 1..) = files.len().checked_sub(3) {
        shown.push(format!("mais {more}"));
    }
    shown.join(", ")
}

fn title(operation: &Operation, conflicts: usize) -> String {
    let files = match conflicts {
        1 => " (1 arquivo)".to_owned(),
        count => format!(" ({count} arquivos)"),
    };
    let name = match (operation.kind, &operation.branch) {
        (OperationKind::Merge, _) => "Mesclagem".to_owned(),
        (OperationKind::CherryPick, _) => "Cherry-pick".to_owned(),
        (OperationKind::Revert, _) => "Reversão".to_owned(),
        (OperationKind::Rebase { step, total }, branch) => {
            let of = branch.as_ref().map(|name| format!(" de {name}")).unwrap_or_default();
            let rebase = format!("Rebase{of}: passo {step} de {total}");
            return if conflicts > 0 { format!("{rebase}, com conflitos{files}") } else { rebase };
        }
    };
    match conflicts {
        0 => format!("{name} em andamento"),
        _ => format!("{name} com conflitos{files}"),
    }
}

fn banner(id: &'static str, color: Hsla, title: String, cx: &Context<GitPanel>) -> gpui_kit::Div {
    v_flex().p_2().gap_2().border_1().border_color(color).rounded(cx.theme().radius).child(
        h_flex()
            .items_start()
            .gap_2()
            .child(Icon::new(AppIcon::Warning).small().flex_none().text_color(color))
            .child(
                div()
                    .id(id)
                    .aria_label(title.clone())
                    .flex_1()
                    .min_w_0()
                    .font_semibold()
                    .child(title)
                    .test_support(),
            ),
    )
}

impl GitPanel {
    pub fn set_blocked(&mut self, blocked: Option<Blocked>, cx: &mut Context<Self>) {
        self.blocked = blocked;
        self.losing = None;
        cx.notify();
    }

    pub fn blocked(&self) -> Option<&Blocked> {
        self.blocked.as_ref()
    }

    /// The branch that could not be deleted without losing commits.
    pub fn set_unmerged(&mut self, branch: Option<String>, cx: &mut Context<Self>) {
        self.unmerged = branch;
        cx.notify();
    }

    pub fn unmerged(&self) -> Option<&String> {
        self.unmerged.as_ref()
    }

    fn cancel_button(id: &'static str, cx: &mut Context<Self>) -> Button {
        Button::new(id).ghost().xsmall().label("Cancelar").on_click(cx.listener(
            |this, _, _, cx| {
                match this.losing.take() {
                    Some(_) => {}
                    None => this.blocked = None,
                }
                cx.notify();
            },
        ))
    }

    pub(super) fn render_blocked(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Blocked { target, files } = self.blocked.clone()?;
        let warning = cx.theme().warning;
        let is_busy = self.busy.is_some();
        let go = |in_the_way| {
            let event = GitEvent::SwitchAnyway(target.clone(), in_the_way);
            cx.listener(move |_, _, _, cx| cx.emit(event.clone()))
        };
        let buttons = h_flex().flex_wrap().gap_1();
        if self.losing == Some(Losing::Changes) {
            let title = "Todas as alterações não confirmadas serão perdidas.".to_owned();
            return Some(
                banner("switch-blocked", cx.theme().danger, title, cx)
                    .child(
                        buttons
                            .child(
                                Button::new("confirm-discard-switch")
                                    .danger()
                                    .xsmall()
                                    .label("Descartar tudo e trocar")
                                    .disabled(is_busy)
                                    .on_click(go(InTheWay::Discard)),
                            )
                            .child(Self::cancel_button("keep-changes", cx)),
                    )
                    .into_any_element(),
            );
        }
        let verb = if files.len() == 1 { "seria sobrescrito" } else { "seriam sobrescritos" };
        let title = format!("{} {verb} ao ir para {}.", names(&files), target.name());
        Some(
            banner("switch-blocked", warning, title, cx)
                .child(
                    buttons
                        .child(
                            Button::new("stash-switch")
                                .primary()
                                .xsmall()
                                .label("Guardar e trocar")
                                .disabled(is_busy)
                                .on_click(go(InTheWay::Stash)),
                        )
                        .child(
                            Button::new("discard-switch")
                                .outline()
                                .xsmall()
                                .label("Descartar e trocar")
                                .disabled(is_busy)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.losing = Some(Losing::Changes);
                                    cx.notify();
                                })),
                        )
                        .child(Self::cancel_button("stay", cx)),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_operation(
        &self,
        status: &Status,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let operation = status.operation.clone()?;
        let conflicts = status.conflicts.len();
        let is_busy = self.busy.is_some();
        let mut buttons = h_flex().flex_wrap().gap_1();
        if self.losing == Some(Losing::Operation) {
            let title = "Abortar perde o que já foi resolvido.".to_owned();
            let abort = GitEvent::AbortOperation(operation);
            return Some(
                banner("operation", cx.theme().danger, title, cx)
                    .child(
                        buttons
                            .child(
                                Button::new("confirm-abort")
                                    .danger()
                                    .xsmall()
                                    .label("Abortar")
                                    .accessibility_label("Confirmar abortar")
                                    .disabled(is_busy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.losing = None;
                                        cx.emit(abort.clone());
                                    })),
                            )
                            .child(Self::cancel_button("keep-operation", cx)),
                    )
                    .into_any_element(),
            );
        }
        let color = if conflicts > 0 { cx.theme().warning } else { cx.theme().info };
        let banner = banner("operation", color, title(&operation, conflicts), cx);
        if let Some(first) = status.conflicts.first() {
            let source = DiffSource::Change(first.clone(), false);
            buttons = buttons.child(
                Button::new("open-conflicts")
                    .primary()
                    .xsmall()
                    .label("Resolver conflitos")
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(GitEvent::ShowDiff(source.clone()));
                    })),
            );
        } else {
            let label = match operation.kind {
                OperationKind::Merge => "Concluir mesclagem",
                _ => "Continuar",
            };
            let go_on = operation.clone();
            buttons = buttons.child(
                Button::new("continue-operation")
                    .primary()
                    .xsmall()
                    .label(label)
                    .disabled(is_busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let message = this.message(cx).trim().to_owned();
                        let message = Some(message).filter(|text| !text.is_empty());
                        cx.emit(GitEvent::ContinueOperation(go_on.clone(), message));
                    })),
            );
        }
        if operation.kind != OperationKind::Merge {
            let skipped = operation.clone();
            buttons = buttons.child(
                Button::new("skip-step")
                    .outline()
                    .xsmall()
                    .label("Pular")
                    .tooltip("Deixa este commit de fora")
                    .disabled(is_busy)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(GitEvent::SkipStep(skipped.clone()));
                    })),
            );
        }
        let buttons = buttons.child(
            Button::new("abort-operation")
                .ghost()
                .xsmall()
                .label("Abortar")
                .disabled(is_busy)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.losing = Some(Losing::Operation);
                    cx.notify();
                })),
        );
        Some(banner.child(buttons).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_where_it_stopped() {
        let operation = |kind, branch: Option<&str>| Operation {
            kind,
            branch: branch.map(Into::into),
            message: None,
        };
        let merge = operation(OperationKind::Merge, None);
        assert_eq!(title(&merge, 2), "Mesclagem com conflitos (2 arquivos)");
        assert_eq!(title(&merge, 0), "Mesclagem em andamento");
        let rebase = operation(OperationKind::Rebase { step: 2, total: 3 }, Some("x"));
        assert_eq!(title(&rebase, 0), "Rebase de x: passo 2 de 3");
        assert_eq!(title(&rebase, 1), "Rebase de x: passo 2 de 3, com conflitos (1 arquivo)");
    }

    #[test]
    fn long_lists_are_cut() {
        let files: Vec<_> = ["a/A.cs", "B.cs", "C.cs", "D.cs", "E.cs"].map(Into::into).into();
        assert_eq!(names(&files), "A.cs, B.cs, C.cs, mais 2");
        assert_eq!(names(&files[..2]), "A.cs, B.cs");
    }
}
