//! "Configurar projetos de inicialização...": how Start chooses the project, as in Visual Studio.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use gpui_kit::{
    AsyncWindowContext, ParentElement as _, SharedString, Styled as _,
    component::{
        ActiveTheme as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        radio::{Radio, RadioGroup},
        v_flex,
    },
    div,
};
use olaria_core::config::session::StartupMode;

use crate::theme::{ui, ui_px};

/// A project that can be started: its name and `.csproj`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runnable {
    pub name: String,
    pub file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Choice {
    mode: StartupMode,
    project: Option<usize>,
}

/// Shows the options and waits. `None` if the user cancels; otherwise the mode and, for a single
/// project, which one.
pub async fn configure_startup(
    projects: Vec<Runnable>,
    mode: StartupMode,
    current: Option<PathBuf>,
    cx: &mut AsyncWindowContext,
) -> Option<(StartupMode, Option<PathBuf>)> {
    let selected = current.and_then(|current| projects.iter().position(|p| p.file == current));
    let state = Rc::new(RefCell::new(Choice { mode, project: selected.or(Some(0)) }));
    let (sender, receiver) = async_channel::bounded(1);
    let names: Vec<SharedString> = projects.iter().map(|p| p.name.clone().into()).collect();
    let files: Vec<PathBuf> = projects.into_iter().map(|p| p.file).collect();
    cx.update(|window, cx| {
        window.open_dialog(cx, move |dialog, _, cx| {
            let choice = state.borrow().clone();
            let modes = {
                let state = state.clone();
                RadioGroup::vertical("startup-mode")
                    .selected_index(Some(match choice.mode {
                        StartupMode::CurrentSelection => 0,
                        StartupMode::Single => 1,
                    }))
                    .child(Radio::new("current").label("Seleção atual"))
                    .child(Radio::new("single").label("Projeto de inicialização único"))
                    .on_click(move |index, window, _| {
                        let mode = match index {
                            0 => StartupMode::CurrentSelection,
                            _ => StartupMode::Single,
                        };
                        state.borrow_mut().mode = mode;
                        window.refresh();
                    })
            };
            let list =
                {
                    let state = state.clone();
                    RadioGroup::vertical("startup-project")
                        .selected_index(choice.project)
                        .disabled(choice.mode != StartupMode::Single)
                        .children(names.iter().enumerate().map(|(index, name)| {
                            Radio::new(("project", index)).label(name.clone())
                        }))
                        .on_click(move |index, window, _| {
                            state.borrow_mut().project = Some(*index);
                            window.refresh();
                        })
                };
            let apply = {
                let (sender, state, files) = (sender.clone(), state.clone(), files.clone());
                Button::new("apply").primary().label("Aplicar").on_click(move |_, window, cx| {
                    let choice = state.borrow().clone();
                    let project = choice.project.and_then(|index| files.get(index).cloned());
                    sender.try_send((choice.mode, project)).ok();
                    window.close_dialog(cx);
                })
            };
            let cancel = Button::new("cancel")
                .outline()
                .label("Cancelar")
                .on_click(|_, window, cx| window.close_dialog(cx));
            let hint = match choice.mode {
                StartupMode::CurrentSelection => "Iniciar roda o projeto do arquivo aberto.",
                StartupMode::Single => "Iniciar roda sempre o projeto escolhido.",
            };
            dialog
                .w(ui_px(460., cx))
                .overlay_closable(false)
                .title("Projetos de inicialização")
                .child(
                    v_flex()
                        .gap_3()
                        .child(modes)
                        .child(div().pl(ui(24.)).child(list))
                        // As in Visual Studio, after the single project and its list.
                        .child(
                            Radio::new("multiple")
                                .label("Vários projetos de inicialização")
                                .tooltip("Em breve")
                                .disabled(true),
                        )
                        .child(div().text_sm().text_color(cx.theme().muted_foreground).child(hint)),
                )
                .footer(DialogFooter::new().child(h_flex().gap_2().child(cancel).child(apply)))
        });
    })
    .ok()?;
    receiver.recv().await.ok()
}
