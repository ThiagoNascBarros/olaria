//! "Configurar projetos de inicialização...": how Start chooses the project, as in Visual Studio.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use gpui_kit::{
    AsyncWindowContext, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        dialog::DialogFooter,
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        radio::{Radio, RadioGroup},
        v_flex,
    },
    div,
};
use olaria_core::config::session::{StartupAction, StartupMode, StartupProject};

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
    /// What to do with each project, when several start.
    actions: Vec<StartupAction>,
}

/// What the dialog chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupChoice {
    pub mode: StartupMode,
    /// For a single project, which one.
    pub project: Option<PathBuf>,
    pub several: Vec<StartupProject>,
}

/// Shows the options and waits. `None` if the user cancels.
pub async fn configure_startup(
    projects: Vec<Runnable>,
    mode: StartupMode,
    current: Option<PathBuf>,
    several: &[StartupProject],
    cx: &mut AsyncWindowContext,
) -> Option<StartupChoice> {
    let action = |file: &PathBuf| {
        let item = several.iter().find(|item| item.project == *file);
        item.map(|item| item.action).unwrap_or_default()
    };
    let actions = projects.iter().map(|project| action(&project.file)).collect();
    let selected = current.and_then(|current| projects.iter().position(|p| p.file == current));
    let state = Rc::new(RefCell::new(Choice { mode, project: selected.or(Some(0)), actions }));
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
                        StartupMode::Multiple => 2,
                    }))
                    .child(Radio::new("current").label("Seleção atual"))
                    .child(Radio::new("single").label("Projeto de inicialização único"))
                    .child(Radio::new("multiple").label("Vários projetos de inicialização"))
                    .on_click(move |index, window, _| {
                        let mode = match index {
                            0 => StartupMode::CurrentSelection,
                            1 => StartupMode::Single,
                            _ => StartupMode::Multiple,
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
            let table =
                names.iter().zip(&choice.actions).enumerate().map(|(index, (name, now))| {
                    let (state, now) = (state.clone(), *now);
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                        .child(
                            Button::new(("action", index))
                                .small()
                                .outline()
                                .w(ui(180.))
                                .label(now.label())
                                .accessibility_label(format!("Ação de {name}"))
                                .dropdown_caret(true)
                                .dropdown_menu(move |menu, _, _| {
                                    StartupAction::ALL.into_iter().fold(menu, |menu, action| {
                                        let state = state.clone();
                                        menu.item(
                                            PopupMenuItem::new(action.label())
                                                .checked(action == now)
                                                .on_click(move |_, window, _| {
                                                    state.borrow_mut().actions[index] = action;
                                                    window.refresh();
                                                }),
                                        )
                                    })
                                }),
                        )
                });
            let table = v_flex().gap_1().children(table);
            let starts_nothing = choice.mode == StartupMode::Multiple
                && choice.actions.iter().all(|action| *action == StartupAction::None);
            let apply = {
                let (sender, state, files) = (sender.clone(), state.clone(), files.clone());
                Button::new("apply").primary().label("Aplicar").disabled(starts_nothing).on_click(
                    move |_, window, cx| {
                        let Choice { mode, project, actions } = state.borrow().clone();
                        let project = project.and_then(|index| files.get(index).cloned());
                        let several = files
                            .iter()
                            .cloned()
                            .zip(actions)
                            .map(|(project, action)| StartupProject { project, action })
                            .collect();
                        sender.try_send(StartupChoice { mode, project, several }).ok();
                        window.close_dialog(cx);
                    },
                )
            };
            let cancel = Button::new("cancel")
                .outline()
                .label("Cancelar")
                .on_click(|_, window, cx| window.close_dialog(cx));
            let hint = match choice.mode {
                StartupMode::CurrentSelection => "Iniciar roda o projeto do arquivo aberto.",
                StartupMode::Single => "Iniciar roda sempre o projeto escolhido.",
                StartupMode::Multiple => "Iniciar roda os projetos marcados, juntos.",
            };
            dialog
                .w(ui_px(460., cx))
                .overlay_closable(false)
                .title("Projetos de inicialização")
                .child(
                    v_flex()
                        .gap_3()
                        .child(modes)
                        .child(div().pl(ui(24.)).child(match choice.mode {
                            StartupMode::Multiple => table.into_any_element(),
                            _ => list.into_any_element(),
                        }))
                        .child(div().text_sm().text_color(cx.theme().muted_foreground).child(hint)),
                )
                .footer(DialogFooter::new().child(h_flex().gap_2().child(cancel).child(apply)))
        });
    })
    .ok()?;
    receiver.recv().await.ok()
}
