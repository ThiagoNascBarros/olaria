//! Run options: project, profile, where to run and run state.

use std::path::PathBuf;

use gpui_kit::{
    Action, Context, IntoElement, ParentElement as _, SharedString, Styled as _,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Side, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::config::session::{RunChoice, StartupMode};

use super::{EditorView, RunOptions};
use crate::{
    actions::{Debug, Pause, RunOutside, StepInto, StepOut, StepOver, Stop, Watch},
    assets::AppIcon,
};

impl EditorView {
    pub fn run_choice(&self) -> &RunChoice {
        &self.run_choice
    }

    /// Receives the options and reuses the previous session's choice where it still applies.
    pub fn set_run_options(
        &mut self,
        options: RunOptions,
        choice: RunChoice,
        cx: &mut Context<Self>,
    ) {
        self.run_options = options;
        let before = self.run_choice.build_config();
        self.run_choice = choice;
        if self.run_choice.build_config() != before {
            cx.emit(super::EditorEvent::ConfigChosen);
        }
        self.fix_run_choice();
        self.follow_selection(cx);
        self.sync_explorer_startup(cx);
        cx.notify();
    }

    pub(super) fn fix_run_choice(&mut self) {
        let projects = &self.run_options.projects;
        let is_valid = |file: &PathBuf| projects.iter().any(|project| project.file == *file);
        if !self.run_choice.project.as_ref().is_some_and(is_valid) {
            self.run_choice.project = projects.first().map(|project| project.file.clone());
        }
        let profiles = self.profiles();
        if !self.run_choice.profile.as_ref().is_some_and(|profile| profiles.contains(profile)) {
            self.run_choice.profile = profiles.first().cloned();
        }
    }

    pub(super) fn profiles(&self) -> Vec<String> {
        let project = self.run_choice.project.as_ref();
        project.and_then(|file| self.run_options.profiles.get(file)).cloned().unwrap_or_default()
    }

    pub(super) fn change_run(
        &mut self,
        change: impl FnOnce(&mut RunChoice),
        cx: &mut Context<Self>,
    ) {
        change(&mut self.run_choice);
        self.fix_run_choice();
        self.follow_selection(cx);
        self.sync_explorer_startup(cx);
        cx.notify();
    }

    /// Status bar text during a long-running job.
    pub fn set_busy(&mut self, busy: Option<&'static str>, cx: &mut Context<Self>) {
        self.busy = busy;
        if busy.is_some() {
            self.note = None;
        }
        self.sync_explorer_busy(cx);
        cx.notify();
    }

    /// How the last job ended, in the status bar until the next one starts.
    pub fn set_note(&mut self, note: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.note = Some(note.into());
        cx.notify();
    }

    /// The tree's build commands are off while something builds or runs.
    fn sync_explorer_busy(&self, cx: &mut Context<Self>) {
        let busy = self.busy.is_some() || self.running;
        self.explorer().update(cx, |explorer, _| explorer.set_busy(busy));
    }

    pub fn set_outside(&mut self, outside: bool, cx: &mut Context<Self>) {
        self.run_choice.outside = outside;
        cx.notify();
    }

    pub fn set_running(&mut self, running: bool, outside: bool, cx: &mut Context<Self>) {
        self.running = running;
        self.running_outside = outside;
        self.sync_explorer_busy(cx);
        cx.notify();
    }

    /// Configuration, project, profile and the Start and Stop buttons.
    pub(super) fn render_run_controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let menu =
            |id: &'static str, label: SharedString, hint: &'static str, items: Vec<RunItem>| {
                let this = this.clone();
                Button::new(id)
                    .small()
                    .outline()
                    .label(label)
                    .accessibility_label(hint)
                    .tooltip(hint)
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu, _, _| {
                        for RunItem { label, checked, change } in items.clone() {
                            let this = this.clone();
                            let item = PopupMenuItem::new(label).checked(checked).on_click(
                                move |_, _, cx| {
                                    let change = change.clone();
                                    this.update(cx, |this, cx| {
                                        this.change_run(|choice| *choice = change, cx);
                                    });
                                },
                            );
                            menu = menu.item(item);
                        }
                        menu
                    })
            };
        let choice = &self.run_choice;
        let item = |label: String, checked: bool, change: RunChoice| RunItem {
            label: label.into(),
            checked,
            change,
        };
        let is_single = choice.startup != StartupMode::Multiple;
        let projects = self.run_options.projects.iter().map(|project| {
            let change = RunChoice {
                project: Some(project.file.clone()),
                profile: None,
                startup: StartupMode::Single,
                ..choice.clone()
            };
            let is_chosen = is_single && choice.project.as_ref() == Some(&project.file);
            item(project.name.clone(), is_chosen, change)
        });
        let projects: Vec<_> = projects.collect();
        let profiles = self.profiles().into_iter().map(|profile| {
            let checked = choice.profile.as_ref() == Some(&profile);
            item(profile.clone(), checked, RunChoice { profile: Some(profile), ..choice.clone() })
        });
        let profiles: Vec<_> = profiles.collect();

        let project = projects.iter().find(|project| project.checked);
        let project = project.map(|project| project.label.clone());
        let project = match is_single {
            true => project,
            false => (!self.starting().is_empty()).then(|| "Vários projetos".into()),
        };
        let is_active = self.running || self.busy.is_some();
        let debugger = self.debugger.read(cx);
        let (is_debugging, is_stopped) = (debugger.is_active(), debugger.stopped().is_some());
        let is_running = debugger.sessions().iter().any(|session| !session.is_stopped());
        let lists = self.render_config_lists(cx);
        let command =
            |id: &'static str, icon: AppIcon, label: &'static str, action: Box<dyn Action>| {
                Button::new(id)
                    .small()
                    .ghost()
                    .icon(Icon::new(icon).text_color(cx.theme().info))
                    .tooltip(label)
                    .accessibility_label(label)
                    .disabled(!is_stopped)
                    .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
            };
        h_flex()
            .gap_1p5()
            .child(lists)
            .when(projects.len() > 1, |bar| {
                let label = project.clone().unwrap_or_default();
                bar.child(menu("run-project", label, "Projeto de inicialização", projects))
            })
            .when(profiles.len() > 1 && is_single, |bar| {
                let label = choice.profile.clone().unwrap_or_default().into();
                bar.child(menu("run-profile", label, "Perfil de execução", profiles))
            })
            .child(
                Button::new("run")
                    .small()
                    .outline()
                    .icon(Icon::new(AppIcon::Play).text_color(cx.theme().success))
                    .label(match is_debugging {
                        true => "Continuar".into(),
                        false => project.clone().unwrap_or_else(|| "Iniciar".into()),
                    })
                    .tooltip(if is_debugging { "Continuar (F5)" } else { "Iniciar e depurar (F5)" })
                    .accessibility_label(if is_debugging { "Continuar" } else { "Iniciar" })
                    .disabled(match is_debugging {
                        true => !is_stopped,
                        false => project.is_none() || self.busy.is_some(),
                    })
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Debug), cx)),
            )
            .when(!is_debugging, |bar| bar.child(self.render_where_to_run()))
            .when(!is_active, |bar| {
                bar.child(
                    Button::new("watch")
                        .small()
                        .ghost()
                        .icon(Icon::new(AppIcon::Fire).text_color(cx.theme().primary))
                        .tooltip("Iniciar com Hot Reload (Alt+F10)")
                        .accessibility_label("Iniciar com Hot Reload")
                        .disabled(project.is_none())
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(Watch), cx)),
                )
            })
            .when(is_debugging, |bar| {
                bar.child(
                    command("pause", AppIcon::Pause, "Pausar (Ctrl+Alt+Break)", Box::new(Pause))
                        .disabled(!is_running),
                )
            })
            .when(is_active, |bar| {
                bar.child(
                    Button::new("stop")
                        .small()
                        .ghost()
                        .icon(Icon::new(AppIcon::Stop).text_color(cx.theme().danger))
                        .tooltip("Parar (Shift+F5)")
                        .accessibility_label("Parar")
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(Stop), cx)),
                )
            })
            .when(is_debugging, |bar| {
                let (over, into) = ("Contornar (F10)", "Intervir (F11)");
                bar.child(command("step-over", AppIcon::StepOver, over, Box::new(StepOver)))
                    .child(command("step-into", AppIcon::StepInto, into, Box::new(StepInto)))
                    .child(command(
                        "step-out",
                        AppIcon::StepOut,
                        "Sair do método (Shift+F11)",
                        Box::new(StepOut),
                    ))
            })
    }

    /// Arrow next to Start, with the terminal that will receive the program.
    pub(super) fn render_where_to_run(&self) -> impl IntoElement + use<> {
        let outside = self.run_choice.outside;
        let icon = if outside { AppIcon::Console } else { AppIcon::PanelBottom };
        Button::new("run-where")
            .small()
            .ghost()
            .tooltip("Onde executar")
            .accessibility_label("Onde executar")
            // As content, not as an icon: with only an icon the button is square and cuts off the arrow.
            .child(Icon::new(icon).small())
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let option = |icon: AppIcon, label: &'static str, hint: &'static str, value| {
                    PopupMenuItem::element(move |_, cx| {
                        v_flex().py_1().child(label).child(
                            div().text_xs().text_color(cx.theme().muted_foreground).child(hint),
                        )
                    })
                    .accessibility_label(label)
                    .icon(icon)
                    .checked(outside == value)
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(Box::new(RunOutside(value)), cx);
                    })
                };
                menu.check_side(Side::Right)
                    .item(option(
                        AppIcon::PanelBottom,
                        "Terminal da Olaria",
                        "Em uma aba do painel de baixo",
                        false,
                    ))
                    .item(option(
                        AppIcon::Console,
                        "Terminal do Linux",
                        "Em uma janela do terminal do sistema",
                        true,
                    ))
            })
    }
}

#[derive(Clone)]
struct RunItem {
    label: SharedString,
    checked: bool,
    change: RunChoice,
}
