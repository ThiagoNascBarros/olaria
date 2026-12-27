//! "Publicar": the page of a project's publish profiles, as in Visual Studio. A profile is chosen
//! at the top; its summary is edited in place and each change goes to the `.pubxml` at once.

use std::path::{Path, PathBuf};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        spinner::Spinner,
        v_flex,
    },
    div,
};
use olaria_core::dotnet::publish::{PublishProfile, RUNTIMES, Setting};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublishEvent {
    /// "Novo perfil" (or the first one): a "Pasta" profile.
    Create,
    Rename(PathBuf, String),
    Delete(PathBuf),
    Set(PathBuf, Setting, String),
    Publish(PublishProfile),
    OpenFolder(PathBuf),
    CopyPath(PathBuf),
    CloseRequested,
}

/// Where the last publish is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublishState {
    Idle,
    Publishing,
    Done(PathBuf),
    Failed,
}

pub struct PublishPanel {
    project: PathBuf,
    name: SharedString,
    profiles: Vec<PublishProfile>,
    /// File of the profile shown.
    selected: Option<PathBuf>,
    frameworks: Vec<String>,
    state: PublishState,
    /// The name being typed, when "Renomear" turned the list into a field.
    renaming: Option<Entity<InputState>>,
    folder: Entity<InputState>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PublishEvent> for PublishPanel {}
impl EventEmitter<PanelEvent> for PublishPanel {}

impl PublishPanel {
    pub fn new(project: &Path, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let folder = cx.new(|cx| InputState::new(window, cx));
        let commit = cx.subscribe(&folder, |this, field, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                return;
            }
            let value = field.read(cx).value().trim().to_owned();
            if let Some(profile) = this.profile().filter(|it| it.publish_dir != value) {
                let file = profile.file.clone();
                cx.emit(PublishEvent::Set(file, Setting::PublishDir, value));
            }
        });
        let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        Self {
            project: project.to_path_buf(),
            name: format!("Publicar {name}").into(),
            profiles: Vec::new(),
            selected: None,
            frameworks: Vec::new(),
            state: PublishState::Idle,
            renaming: None,
            folder,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![commit],
        }
    }

    pub fn project(&self) -> &Path {
        &self.project
    }

    pub fn profiles(&self) -> &[PublishProfile] {
        &self.profiles
    }

    pub fn profile(&self) -> Option<&PublishProfile> {
        let selected = self.selected.as_ref()?;
        self.profiles.iter().find(|profile| &profile.file == selected)
    }

    pub fn state(&self) -> &PublishState {
        &self.state
    }

    /// Shows the profiles read from disk, keeping the chosen one or choosing `chosen`.
    pub fn set_profiles(
        &mut self,
        profiles: Vec<PublishProfile>,
        frameworks: Vec<String>,
        chosen: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keep = chosen.or(self.selected.take());
        self.selected = keep
            .filter(|file| profiles.iter().any(|profile| &profile.file == file))
            .or_else(|| profiles.first().map(|profile| profile.file.clone()));
        self.profiles = profiles;
        self.frameworks = frameworks;
        let dir = self.profile().map(|profile| profile.publish_dir.clone()).unwrap_or_default();
        self.folder.update(cx, |field, cx| field.set_value(dir, window, cx));
        cx.notify();
    }

    pub fn set_state(&mut self, state: PublishState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }

    fn choose(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(file);
        self.renaming = None;
        self.state = PublishState::Idle;
        let dir = self.profile().map(|profile| profile.publish_dir.clone()).unwrap_or_default();
        self.folder.update(cx, |field, cx| field.set_value(dir, window, cx));
        cx.notify();
    }

    /// "Renomear": the name becomes a field in the same place, as in the Solution Explorer.
    pub fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.profile() else { return };
        let name = profile.name.clone();
        let field = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let commit = cx.subscribe_in(&field, window, |this, field, event: &InputEvent, _, cx| {
            if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                return;
            }
            let name = field.read(cx).value().trim().to_owned();
            this.renaming = None;
            if let Some(profile) = this.profile().filter(|it| it.name != name) {
                cx.emit(PublishEvent::Rename(profile.file.clone(), name));
            }
            cx.notify();
        });
        field.update(cx, |field, cx| field.focus(window, cx));
        self._subscriptions.push(commit);
        self.renaming = Some(field);
        cx.notify();
    }

    fn set(&self, setting: Setting, value: impl Into<String>, cx: &mut Context<Self>) {
        if let Some(profile) = self.profile() {
            cx.emit(PublishEvent::Set(profile.file.clone(), setting, value.into()));
        }
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity();
        let profiles = self.profiles.clone();
        let current = self.selected.clone();
        let label = self.profile().map_or("Nenhum perfil".to_owned(), |it| it.name.clone());
        let chooser: AnyElement = match &self.renaming {
            Some(field) => div()
                .w(ui(260.))
                .child(Input::new(field).id("publish-rename").aria_label("Nome do perfil"))
                .into_any_element(),
            None => Button::new("publish-profile")
                .outline()
                .w(ui(260.))
                .justify_between()
                .label(label)
                .accessibility_label("Perfil de publicação")
                .disabled(profiles.is_empty())
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for profile in &profiles {
                        let (this, file) = (this.clone(), profile.file.clone());
                        let checked = Some(&profile.file) == current.as_ref();
                        menu = menu.item(
                            PopupMenuItem::new(profile.name.clone()).checked(checked).on_click(
                                move |_, window, cx| {
                                    let file = file.clone();
                                    this.update(cx, |this, cx| this.choose(file, window, cx));
                                },
                            ),
                        );
                    }
                    menu
                })
                .into_any_element(),
        };
        let has_profile = self.profile().is_some();
        let publishing = self.state == PublishState::Publishing;
        let blocked = self.profile().and_then(PublishProfile::problem).is_some();
        h_flex()
            .gap_2()
            .items_center()
            .child(chooser)
            .child(
                Button::new("publish-new")
                    .ghost()
                    .small()
                    .icon(Icon::new(AppIcon::Add))
                    .label("Novo perfil")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PublishEvent::Create))),
            )
            .child(
                Button::new("publish-rename-button")
                    .ghost()
                    .small()
                    .icon(Icon::new(AppIcon::Rename))
                    .label("Renomear")
                    .disabled(!has_profile)
                    .on_click(cx.listener(|this, _, window, cx| this.start_rename(window, cx))),
            )
            .child(
                Button::new("publish-delete")
                    .ghost()
                    .small()
                    .icon(Icon::new(AppIcon::Delete))
                    .label("Excluir")
                    .disabled(!has_profile)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(profile) = this.profile() {
                            cx.emit(PublishEvent::Delete(profile.file.clone()));
                        }
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("publish-run")
                    .primary()
                    .icon(Icon::new(AppIcon::CloudArrowUp))
                    .label("Publicar")
                    .disabled(!has_profile || publishing || blocked)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(profile) = this.profile().cloned() {
                            cx.emit(PublishEvent::Publish(profile));
                        }
                    })),
            )
            .into_any_element()
    }

    fn render_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let row = |color| {
            h_flex()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(ui(6.))
                .border_1()
                .border_color(color)
                .items_center()
        };
        match &self.state {
            PublishState::Idle => None,
            PublishState::Publishing => Some(
                row(theme.border)
                    .child(Spinner::new().small())
                    .child("Publicando... a saída aparece em Saída › Compilação.")
                    .into_any_element(),
            ),
            PublishState::Failed => Some(
                row(theme.danger)
                    .child(Icon::new(AppIcon::Error).text_color(theme.danger))
                    .child("A publicação falhou. Veja a Lista de Erros e a Saída.")
                    .into_any_element(),
            ),
            PublishState::Done(folder) => {
                let (open, copy) = (folder.clone(), folder.clone());
                Some(
                    row(theme.success)
                        .child(Icon::new(AppIcon::Checkmark).text_color(theme.success))
                        .child(
                            v_flex()
                                .flex_1()
                                .child(div().font_semibold().child("Publicação concluída"))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(folder.display().to_string()),
                                ),
                        )
                        .child(
                            Button::new("publish-open-folder")
                                .outline()
                                .small()
                                .icon(Icon::new(AppIcon::FolderOpen))
                                .label("Abrir pasta")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(PublishEvent::OpenFolder(open.clone()));
                                })),
                        )
                        .child(
                            Button::new("publish-copy-path")
                                .ghost()
                                .small()
                                .icon(Icon::new(AppIcon::Copy))
                                .label("Copiar caminho")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(PublishEvent::CopyPath(copy.clone()));
                                })),
                        )
                        .into_any_element(),
                )
            }
        }
    }

    fn choice(
        &self,
        id: &'static str,
        label: &'static str,
        current: String,
        choices: Vec<(String, String)>,
        setting: Setting,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let shown = choices
            .iter()
            .find(|(value, _)| *value == current)
            .map_or(current.clone(), |(_, text)| text.clone());
        Button::new(id)
            .outline()
            .small()
            .w(ui(320.))
            .justify_between()
            .label(shown)
            .accessibility_label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (value, text) in &choices {
                    let (this, value) = (this.clone(), value.clone());
                    let item = PopupMenuItem::new(text.clone()).checked(value == current);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        let value = value.clone();
                        this.update(cx, |this, cx| this.set(setting, value, cx));
                    }));
                }
                menu
            })
            .into_any_element()
    }

    fn render_summary(&self, profile: &PublishProfile, cx: &mut Context<Self>) -> AnyElement {
        let row = |label: &'static str, control: AnyElement, cx: &App| {
            h_flex()
                .gap_3()
                .min_h(ui(34.))
                .child(div().w(ui(180.)).text_color(cx.theme().muted_foreground).child(label))
                .child(control)
        };
        let pairs = |values: &[&str]| -> Vec<(String, String)> {
            values.iter().map(|it| ((*it).to_owned(), (*it).to_owned())).collect()
        };
        let mut frameworks = self.frameworks.clone();
        if !frameworks.contains(&profile.target_framework) && !profile.target_framework.is_empty() {
            frameworks.push(profile.target_framework.clone());
        }
        let frameworks: Vec<_> = frameworks.iter().map(|it| (it.clone(), it.clone())).collect();
        let configuration = self.choice(
            "publish-configuration",
            "Configuração",
            profile.configuration.clone(),
            pairs(&["Debug", "Release"]),
            Setting::Configuration,
            cx,
        );
        let framework = self.choice(
            "publish-framework",
            "Estrutura de destino",
            profile.target_framework.clone(),
            frameworks,
            Setting::TargetFramework,
            cx,
        );
        let mode = self.choice(
            "publish-mode",
            "Modo de implantação",
            profile.self_contained.to_string(),
            vec![
                ("false".into(), "Dependente de estrutura".into()),
                ("true".into(), "Autocontido".into()),
            ],
            Setting::SelfContained,
            cx,
        );
        let runtimes = RUNTIMES.iter().map(|(v, t)| ((*v).to_owned(), (*t).to_owned())).collect();
        let runtime = self.choice(
            "publish-runtime",
            "Runtime de destino",
            profile.runtime.clone(),
            runtimes,
            Setting::Runtime,
            cx,
        );
        let folder = div()
            .w(ui(420.))
            .child(Input::new(&self.folder).id("publish-folder").aria_label("Local de destino"))
            .into_any_element();
        v_flex()
            .gap_1()
            .child(div().pt_2().pb_1().text_size(ui(15.)).font_semibold().child("Resumo"))
            .child(row("Destino", div().child("Pasta").into_any_element(), cx))
            .child(row("Local de destino", folder, cx))
            .child(row("Configuração", configuration, cx))
            .child(row("Estrutura de destino", framework, cx))
            .child(row("Modo de implantação", mode, cx))
            .child(row("Runtime de destino", runtime, cx))
            .into_any_element()
    }

    fn render_options(&self, profile: &PublishProfile, cx: &mut Context<Self>) -> AnyElement {
        let portable = profile.runtime.is_empty();
        let check = |id: &'static str,
                     label: &'static str,
                     on: bool,
                     setting,
                     off: bool,
                     cx: &mut Context<Self>| {
            Checkbox::new(id)
                .label(label)
                .accessibility_label(label)
                .checked(on)
                .disabled(off)
                .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                    this.set(setting, checked.to_string(), cx);
                }))
        };
        let problem = profile.problem().map(|text| {
            h_flex()
                .gap_1p5()
                .text_color(cx.theme().warning)
                .child(Icon::new(AppIcon::Warning).size(ui(14.)))
                .child(text)
        });
        v_flex()
            .gap_2()
            .child(
                div()
                    .pt_4()
                    .pb_1()
                    .text_size(ui(15.))
                    .font_semibold()
                    .child("Opções de publicação de arquivo"),
            )
            .child(check(
                "publish-single-file",
                "Produzir um único arquivo",
                profile.single_file,
                Setting::SingleFile,
                portable && !profile.single_file,
                cx,
            ))
            .child(check(
                "publish-ready-to-run",
                "Habilitar a compilação ReadyToRun",
                profile.ready_to_run,
                Setting::ReadyToRun,
                portable && !profile.ready_to_run,
                cx,
            ))
            .child(check(
                "publish-trim",
                "Cortar código não utilizado",
                profile.trimmed,
                Setting::Trimmed,
                (portable || !profile.self_contained) && !profile.trimmed,
                cx,
            ))
            .child(check(
                "publish-delete-existing",
                "Excluir todos os arquivos existentes antes de publicar",
                profile.delete_existing,
                Setting::DeleteExisting,
                false,
                cx,
            ))
            .children(problem)
            .into_any_element()
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_3()
            .pt_6()
            .items_start()
            .child(
                div().text_size(ui(15.)).child("Este projeto ainda não tem perfis de publicação."),
            )
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child("Um perfil de pasta gera os arquivos para distribuir o aplicativo."),
            )
            .child(
                Button::new("publish-first")
                    .primary()
                    .icon(Icon::new(AppIcon::FolderAdd))
                    .label("Adicionar perfil de publicação (Pasta)")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PublishEvent::Create))),
            )
            .into_any_element()
    }
}

impl BasePanel for PublishPanel {
    fn panel_name(&self) -> &'static str {
        "publish"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for PublishPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.name.clone())
    }

    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.name.clone();
        h_flex()
            .gap_1p5()
            .child(Icon::new(AppIcon::CloudArrowUp).size(ui(14.)).text_color(cx.theme().info))
            .child(name.clone())
            .child(
                div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(
                    Button::new("close")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                        .accessibility_label(format!("Fechar {name}"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(PublishEvent::CloseRequested);
                        })),
                ),
            )
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for PublishPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PublishPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let profile = self.profile().cloned();
        let toolbar = self.render_toolbar(cx);
        let banner = self.render_banner(cx);
        let body = match &profile {
            Some(profile) => v_flex()
                .child(self.render_summary(profile, cx))
                .child(self.render_options(profile, cx))
                .into_any_element(),
            None => self.render_empty(cx),
        };
        v_flex()
            .id("publish-page")
            .size_full()
            .overflow_y_scroll()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(
                v_flex()
                    .max_w(ui(920.))
                    .p_5()
                    .gap_3()
                    .child(div().text_size(ui(22.)).font_semibold().child("Publicar"))
                    .child(toolbar)
                    .children(banner)
                    .child(body),
            )
    }
}
