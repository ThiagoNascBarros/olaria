//! "Perfis de Inicialização": the profiles of `launchSettings.json` on a screen, as in Visual
//! Studio's Launch Profiles window, opened as a document tab. Each change is written at once.

use std::path::{Path, PathBuf};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::dotnet::csproj::launch::Profile;

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchProfilesEvent {
    /// Writes `profile`, which was called `old` (`None` for a new one).
    Save {
        old: Option<String>,
        profile: Profile,
    },
    Remove(String),
    OpenJson,
    CloseRequested,
}

/// The text fields of the profile shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Executable,
    Arguments,
    Directory,
    LaunchUrl,
    AppUrl,
}

const FIELDS: [Field; 5] =
    [Field::Executable, Field::Arguments, Field::Directory, Field::LaunchUrl, Field::AppUrl];

/// The kinds of profile `dotnet run` and the debugger understand.
const KINDS: [(&str, &str); 2] = [("Project", "Projeto"), ("Executable", "Executável")];

pub struct LaunchProfilesPanel {
    project: PathBuf,
    name: SharedString,
    profiles: Vec<Profile>,
    selected: Option<String>,
    fields: Vec<(Field, Entity<InputState>)>,
    variables: Vec<(Entity<InputState>, Entity<InputState>)>,
    renaming: Option<Entity<InputState>>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<LaunchProfilesEvent> for LaunchProfilesPanel {}
impl EventEmitter<PanelEvent> for LaunchProfilesPanel {}

fn value(profile: &Profile, field: Field) -> String {
    match field {
        Field::Executable => profile.executable_path.clone(),
        Field::Arguments => profile.command_line_args.clone(),
        Field::Directory => profile.working_directory.clone(),
        Field::LaunchUrl => profile.launch_url.clone(),
        Field::AppUrl => profile.application_url.clone(),
    }
}

fn set_value(profile: &mut Profile, field: Field, text: String) {
    match field {
        Field::Executable => profile.executable_path = text,
        Field::Arguments => profile.command_line_args = text,
        Field::Directory => profile.working_directory = text,
        Field::LaunchUrl => profile.launch_url = text,
        Field::AppUrl => profile.application_url = text,
    }
}

impl LaunchProfilesPanel {
    pub fn new(project: &Path, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        let fields = FIELDS
            .iter()
            .map(|field| {
                let input = cx.new(|cx| InputState::new(window, cx));
                subscriptions.push(cx.subscribe(&input, Self::on_field));
                (*field, input)
            })
            .collect();
        let name = project.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        Self {
            project: project.to_path_buf(),
            name: format!("Perfis de {name}").into(),
            profiles: Vec::new(),
            selected: None,
            fields,
            variables: Vec::new(),
            renaming: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    fn on_field(&mut self, _: Entity<InputState>, event: &InputEvent, cx: &mut Context<Self>) {
        if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
            self.commit(cx);
        }
    }

    pub fn project(&self) -> &Path {
        &self.project
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }

    pub fn profile(&self) -> Option<&Profile> {
        let selected = self.selected.as_deref()?;
        self.profiles.iter().find(|profile| profile.name == selected)
    }

    /// Shows the profiles of the file, keeping the chosen one (or choosing `chosen`).
    pub fn set_profiles(
        &mut self,
        profiles: Vec<Profile>,
        chosen: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keep = chosen.or(self.selected.take());
        self.selected = keep
            .filter(|name| profiles.iter().any(|profile| &profile.name == name))
            .or_else(|| profiles.first().map(|profile| profile.name.clone()));
        self.profiles = profiles;
        self.fill(window, cx);
    }

    /// Puts the values of the chosen profile in the fields.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let profile = self.profile().cloned().unwrap_or_default();
        for (field, input) in &self.fields {
            let text = value(&profile, *field);
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        self.variables = profile
            .environment
            .iter()
            .map(|(name, text)| self.variable_row(name, text, window, cx))
            .collect();
        cx.notify();
    }

    fn variable_row(
        &mut self,
        name: &str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Entity<InputState>) {
        let (name, text) = (name.to_owned(), text.to_owned());
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let text = cx.new(|cx| InputState::new(window, cx).default_value(text));
        self._subscriptions.push(cx.subscribe(&name, Self::on_field));
        self._subscriptions.push(cx.subscribe(&text, Self::on_field));
        (name, text)
    }

    /// The profile as the fields show it.
    fn edited(&self, cx: &App) -> Option<Profile> {
        let mut profile = self.profile()?.clone();
        for (field, input) in &self.fields {
            set_value(&mut profile, *field, input.read(cx).value().trim().to_owned());
        }
        profile.environment = self
            .variables
            .iter()
            .map(|(name, text)| {
                (name.read(cx).value().trim().to_owned(), text.read(cx).value().to_string())
            })
            .filter(|(name, _)| !name.is_empty())
            .collect();
        Some(profile)
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        let Some(profile) = self.edited(cx) else { return };
        if Some(&profile) != self.profile() {
            self.save(profile, cx);
        }
    }

    fn save(&mut self, profile: Profile, cx: &mut Context<Self>) {
        let old = self.selected.clone();
        if let Some(shown) = self.profiles.iter_mut().find(|it| Some(&it.name) == old.as_ref()) {
            shown.clone_from(&profile);
        }
        self.selected = Some(profile.name.clone());
        cx.emit(LaunchProfilesEvent::Save { old, profile });
        cx.notify();
    }

    fn choose(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(cx);
        self.selected = Some(name);
        self.renaming = None;
        self.fill(window, cx);
    }

    fn free_name(&self, base: &str) -> String {
        let taken = |name: &str| self.profiles.iter().any(|profile| profile.name == name);
        (1..).map(|n| format!("{base} {n}")).find(|name| !taken(name)).unwrap_or_default()
    }

    /// "Novo": a profile of the kind chosen, whose name is typed at once in the list.
    fn create(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.commit(cx);
        let profile = Profile {
            name: self.free_name("Perfil"),
            command_name: kind.to_owned(),
            ..Profile::default()
        };
        self.profiles.push(profile.clone());
        self.selected = Some(profile.name.clone());
        cx.emit(LaunchProfilesEvent::Save { old: None, profile });
        self.fill(window, cx);
        self.start_rename(window, cx);
    }

    fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut profile) = self.edited(cx) else { return };
        profile.name = self.free_name(&profile.name);
        self.profiles.push(profile.clone());
        self.selected = Some(profile.name.clone());
        cx.emit(LaunchProfilesEvent::Save { old: None, profile });
        self.fill(window, cx);
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.selected.take() else { return };
        self.profiles.retain(|profile| profile.name != name);
        self.selected = self.profiles.first().map(|profile| profile.name.clone());
        cx.emit(LaunchProfilesEvent::Remove(name));
        self.fill(window, cx);
    }

    /// "Renomear": the item of the list becomes a field, as in the Solution Explorer.
    pub fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.selected.clone() else { return };
        let field = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let commit = cx.subscribe_in(&field, window, |this, field, event: &InputEvent, _, cx| {
            if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                return;
            }
            let name = field.read(cx).value().trim().to_owned();
            this.renaming = None;
            if let Some(mut profile) =
                this.edited(cx).filter(|it| it.name != name && !name.is_empty())
            {
                profile.name = name;
                this.save(profile, cx);
            }
            cx.notify();
        });
        field.update(cx, |field, cx| field.focus(window, cx));
        self._subscriptions.push(commit);
        self.renaming = Some(field);
        cx.notify();
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.selected.clone();
        let rows = self.profiles.iter().enumerate().map(|(index, profile)| {
            let is_selected = selected.as_ref() == Some(&profile.name);
            let name = profile.name.clone();
            let icon =
                if profile.command_name == "Executable" { AppIcon::Project } else { AppIcon::Play };
            match (&self.renaming, is_selected) {
                (Some(field), true) => div()
                    .px_1()
                    .child(
                        Input::new(field).small().id("profile-rename").aria_label("Nome do perfil"),
                    )
                    .into_any_element(),
                _ => h_flex()
                    .id(("profile", index))
                    .aria_label(name.clone())
                    .gap_2()
                    .px_2()
                    .h(ui(28.))
                    .rounded(ui(4.))
                    .when(is_selected, |row| row.bg(cx.theme().accent))
                    .hover(|row| row.bg(cx.theme().accent))
                    .child(Icon::new(icon).size(ui(14.)).text_color(cx.theme().success))
                    .child(name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose(name.clone(), window, cx);
                    }))
                    .test_support()
                    .into_any_element(),
            }
        });
        let this = cx.entity();
        let has = self.profile().is_some();
        let tool = |id: &'static str, icon: AppIcon, label: &'static str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(label)
                .accessibility_label(label)
        };
        v_flex()
            .w(ui(260.))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_1()
                    .p_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(tool("profile-new", AppIcon::Add, "Novo perfil").dropdown_menu(
                        move |mut menu, _, _| {
                            for (kind, label) in KINDS {
                                let this = this.clone();
                                menu = menu.item(PopupMenuItem::new(label).on_click(
                                    move |_, window, cx| {
                                        this.update(cx, |this, cx| this.create(kind, window, cx));
                                    },
                                ));
                            }
                            menu
                        },
                    ))
                    .child(
                        tool("profile-copy", AppIcon::Copy, "Copiar perfil")
                            .disabled(!has)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.duplicate(window, cx)),
                            ),
                    )
                    .child(
                        tool("profile-rename-button", AppIcon::Rename, "Renomear perfil")
                            .disabled(!has)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.start_rename(window, cx)),
                            ),
                    )
                    .child(
                        tool("profile-delete", AppIcon::Delete, "Excluir perfil")
                            .disabled(!has)
                            .on_click(cx.listener(|this, _, window, cx| this.remove(window, cx))),
                    ),
            )
            .child(v_flex().p_1().gap_0p5().children(rows))
            .into_any_element()
    }

    fn input(&self, field: Field, label: &'static str, wide: f32) -> AnyElement {
        let input = self.fields.iter().find(|(it, _)| *it == field).map(|(_, input)| input.clone());
        let Some(input) = input else { return div().into_any_element() };
        div()
            .w(ui(wide))
            .child(
                Input::new(&input)
                    .id(SharedString::from(format!("launch-{label}")))
                    .aria_label(label),
            )
            .into_any_element()
    }

    fn render_form(&self, profile: &Profile, cx: &mut Context<Self>) -> AnyElement {
        let section = |title: &'static str, hint: &'static str, control: AnyElement, cx: &App| {
            v_flex()
                .gap_1()
                .pb_3()
                .child(div().font_semibold().child(title))
                .when(!hint.is_empty(), |it| {
                    it.child(div().text_xs().text_color(cx.theme().muted_foreground).child(hint))
                })
                .child(control)
        };
        let this = cx.entity();
        let kind = profile.command_name.clone();
        let kind_label = KINDS.iter().find(|(it, _)| *it == kind).map_or(kind.as_str(), |(_, l)| l);
        let kinds = Button::new("launch-kind")
            .outline()
            .small()
            .w(ui(240.))
            .justify_between()
            .label(kind_label.to_owned())
            .accessibility_label("Tipo de perfil")
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (value, label) in KINDS {
                    let this = this.clone();
                    let item = PopupMenuItem::new(label).checked(value == kind);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            if let Some(mut profile) = this.edited(cx) {
                                profile.command_name = value.to_owned();
                                this.save(profile, cx);
                            }
                        });
                    }));
                }
                menu
            });
        let rows = self.variables.iter().enumerate().map(|(index, (name, text))| {
            h_flex()
                .gap_2()
                .child(
                    div().w(ui(240.)).child(
                        Input::new(name)
                            .small()
                            .id(("variable-name", index))
                            .aria_label(format!("Nome da variável {}", index + 1)),
                    ),
                )
                .child(
                    div().w(ui(320.)).child(
                        Input::new(text)
                            .small()
                            .id(("variable-value", index))
                            .aria_label(format!("Valor da variável {}", index + 1)),
                    ),
                )
                .child(
                    Button::new(("variable-remove", index))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(AppIcon::Delete))
                        .accessibility_label(format!("Remover variável {}", index + 1))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if index < this.variables.len() {
                                this.variables.remove(index);
                                this.commit(cx);
                            }
                        })),
                )
        });
        let variables = v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(div().w(ui(240.)).child("Nome"))
                    .child(div().w(ui(320.)).child("Valor")),
            )
            .children(rows)
            .child(
                div().child(
                    Button::new("variable-add")
                        .ghost()
                        .small()
                        .icon(Icon::new(AppIcon::Add))
                        .label("Adicionar variável")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let row = this.variable_row("", "", window, cx);
                            row.0.update(cx, |field, cx| field.focus(window, cx));
                            this.variables.push(row);
                            cx.notify();
                        })),
                ),
            )
            .into_any_element();
        let browser = Checkbox::new("launch-browser")
            .label("Iniciar navegador")
            .accessibility_label("Iniciar navegador")
            .checked(profile.launch_browser)
            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                if let Some(mut profile) = this.edited(cx) {
                    profile.launch_browser = *checked;
                    this.save(profile, cx);
                }
            }));
        let is_executable = profile.command_name == "Executable";
        v_flex()
            .flex_1()
            .p_5()
            .child(div().text_size(ui(18.)).font_semibold().pb_4().child(profile.name.clone()))
            .child(section("Tipo", "", kinds.into_any_element(), cx))
            .when(is_executable, |form| {
                form.child(section(
                    "Executável",
                    "Caminho do programa a iniciar.",
                    self.input(Field::Executable, "Executável", 560.),
                    cx,
                ))
            })
            .child(section(
                "Argumentos da linha de comando",
                "Passados ao programa ao iniciar.",
                self.input(Field::Arguments, "Argumentos da linha de comando", 560.),
                cx,
            ))
            .child(section(
                "Diretório de trabalho",
                "Pasta em que o programa começa. Vazio: a pasta do projeto.",
                self.input(Field::Directory, "Diretório de trabalho", 560.),
                cx,
            ))
            .child(section("Variáveis de ambiente", "", variables, cx))
            .child(section("", "", browser.into_any_element(), cx))
            .child(section(
                "URL",
                "Endereço aberto no navegador, relativo à URL do aplicativo.",
                self.input(Field::LaunchUrl, "URL", 560.),
                cx,
            ))
            .child(section(
                "URL do aplicativo",
                "Onde o servidor escuta. Separe várias com ponto e vírgula.",
                self.input(Field::AppUrl, "URL do aplicativo", 560.),
                cx,
            ))
            .into_any_element()
    }
}

impl BasePanel for LaunchProfilesPanel {
    fn panel_name(&self) -> &'static str {
        "launch-profiles"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for LaunchProfilesPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(self.name.clone())
    }

    fn title(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self.name.clone();
        h_flex()
            .gap_1p5()
            .child(Icon::new(AppIcon::PlayCircle).size(ui(14.)).text_color(cx.theme().success))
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
                            cx.emit(LaunchProfilesEvent::CloseRequested);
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

impl Focusable for LaunchProfilesPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for LaunchProfilesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = self.render_list(cx);
        let form = match self.profile().cloned() {
            Some(profile) => self.render_form(&profile, cx),
            None => v_flex()
                .flex_1()
                .p_5()
                .gap_2()
                .child("Este projeto não tem perfis de inicialização.")
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child("Crie um com o botão + da lista."),
                )
                .into_any_element(),
        };
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(
                h_flex()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div().text_size(ui(15.)).font_semibold().child("Perfis de Inicialização"),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("launch-json")
                            .ghost()
                            .small()
                            .icon(Icon::new(AppIcon::Code))
                            .label("Abrir launchSettings.json")
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(LaunchProfilesEvent::OpenJson)),
                            ),
                    ),
            )
            .child(
                h_flex().flex_1().min_h_0().items_start().child(list).child(
                    div().id("launch-form").flex_1().h_full().overflow_y_scroll().child(form),
                ),
            )
    }
}
