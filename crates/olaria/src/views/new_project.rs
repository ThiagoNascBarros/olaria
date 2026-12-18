//! "Criar um projeto" screen.

use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputGroup, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    relative,
};
use olaria_core::dotnet::{
    SdkVersion,
    project::{LocationError, NameError, NewProject, parse_location, validate_name},
};

use super::display_path;
use crate::{
    assets::AppIcon,
    theme::{accents, editor_background, ui},
};

const DEFAULT_NAME: &str = "ConsoleApp1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewProjectEvent {
    Cancel,
    /// Choose the folder in the system picker.
    Browse,
    Create(NewProject),
}

/// "Adicionar > Novo projeto": the project goes into an open solution, next to its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddTo {
    pub solution_file: PathBuf,
    /// Solution folder to put it in (names from the root), if one was clicked.
    pub folder: Option<String>,
}

impl AddTo {
    fn solution_name(&self) -> String {
        let stem = self.solution_file.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }

    fn root(&self) -> &std::path::Path {
        self.solution_file.parent().unwrap_or(std::path::Path::new("/"))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CreateStatus {
    #[default]
    Idle,
    /// In progress, with the last line of `dotnet` output.
    Running(SharedString),
    Failed(SharedString),
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Errors {
    name: Option<NameError>,
    location: Option<LocationError>,
    solution: Option<NameError>,
}

pub struct NewProjectView {
    home: PathBuf,
    name: Entity<InputState>,
    location: Entity<InputState>,
    solution: Entity<InputState>,
    /// While `false`, the solution name follows the project name.
    solution_edited: bool,
    same_folder: bool,
    use_program_main: bool,
    aot: bool,
    sdk: Option<Result<SdkVersion, SharedString>>,
    errors: Errors,
    status: CreateStatus,
    adding: Option<AddTo>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<NewProjectEvent> for NewProjectView {}

impl NewProjectView {
    pub fn new(home: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input =
            |text: &str| cx.new(|cx| InputState::new(window, cx).default_value(text.to_owned()));
        let (name, location, solution) =
            (input(DEFAULT_NAME), input("~/projetos"), input(DEFAULT_NAME));
        let subscriptions = vec![
            cx.subscribe_in(&name, window, |this, name, event, window, cx| {
                if matches!(event, InputEvent::Change) && !this.solution_edited {
                    let value = name.read(cx).value();
                    this.solution.update(cx, |solution, cx| solution.set_value(value, window, cx));
                }
                this.on_input(event, cx);
            }),
            cx.subscribe_in(&location, window, |this, _, event, _, cx| this.on_input(event, cx)),
            cx.subscribe_in(&solution, window, |this, _, event, _, cx| {
                this.solution_edited |= matches!(event, InputEvent::Change);
                this.on_input(event, cx);
            }),
        ];
        Self {
            home,
            name,
            location,
            solution,
            solution_edited: false,
            same_folder: false,
            use_program_main: false,
            aot: false,
            sdk: None,
            errors: Errors::default(),
            status: CreateStatus::Idle,
            adding: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus_name(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| name.focus(window, cx));
    }

    pub fn set_sdk(&mut self, sdk: Result<SdkVersion, SharedString>, cx: &mut Context<Self>) {
        self.sdk = Some(sdk);
        cx.notify();
    }

    pub fn set_location(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = display_path(path, &self.home);
        self.location.update(cx, |location, cx| location.set_value(text, window, cx));
        self.validate(cx);
    }

    /// Switches to adding a project to an open solution: the solution fields go away and the
    /// project goes next to the solution file.
    pub fn set_adding_to(&mut self, adding: AddTo, window: &mut Window, cx: &mut Context<Self>) {
        let root = adding.root().to_path_buf();
        self.adding = Some(adding);
        self.set_location(&root, window, cx);
    }

    pub fn adding_to(&self) -> Option<&AddTo> {
        self.adding.as_ref()
    }

    pub fn set_status(&mut self, status: CreateStatus, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }

    /// Folder to open the picker at: what is typed, if it is valid.
    pub fn location(&self, cx: &App) -> Option<PathBuf> {
        parse_location(&self.location.read(cx).value(), &self.home).ok()
    }

    fn is_running(&self) -> bool {
        matches!(self.status, CreateStatus::Running(_))
    }

    fn can_create(&self) -> bool {
        self.errors == Errors::default() && !self.is_running() && matches!(self.sdk, Some(Ok(_)))
    }

    fn on_input(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Change => self.validate(cx),
            InputEvent::PressEnter { .. } => self.submit(cx),
            InputEvent::Focus | InputEvent::Blur => {}
        }
    }

    fn validate(&mut self, cx: &mut Context<Self>) {
        let solution = self.solution.read(cx).value();
        // With the name mirrored, the error already shows in the project field.
        let checks_solution = self.solution_edited && !self.same_folder && self.adding.is_none();
        self.errors = Errors {
            name: validate_name(&self.name.read(cx).value()).err(),
            location: parse_location(&self.location.read(cx).value(), &self.home).err(),
            solution: checks_solution.then(|| validate_name(&solution).err()).flatten(),
        };
        if matches!(self.status, CreateStatus::Failed(_)) {
            self.status = CreateStatus::Idle;
        }
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        self.validate(cx);
        if !self.can_create() {
            return;
        }
        let Some(location) = self.location(cx) else { return };
        cx.emit(NewProjectEvent::Create(self.request(location, cx)));
    }

    fn request(&self, location: PathBuf, cx: &App) -> NewProject {
        let solution = self.solution.read(cx).value();
        NewProject {
            name: self.name.read(cx).value().into(),
            location,
            solution: (!self.same_folder).then(|| solution.into()),
            use_program_main: self.use_program_main,
            aot: self.aot,
        }
    }

    fn render_template(&self, cx: &App) -> impl IntoElement + use<> {
        h_flex()
            .items_start()
            .gap_4()
            .p_4()
            .bg(cx.theme().popover)
            .border_2()
            .border_color(cx.theme().primary)
            .rounded(cx.theme().radius_lg)
            .child(Icon::new(AppIcon::Console).size(ui(30.)).text_color(cx.theme().primary))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().font_semibold().child("Aplicativo de console"))
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child("Programa de linha de comando para Linux, Windows e macOS"),
                    )
                    .child(
                        div()
                            .mt_1()
                            .flex_none()
                            .self_start()
                            .px_2()
                            .rounded(ui(4.))
                            .bg(cx.theme().muted)
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_color(accents(cx).teal)
                            .child("C#"),
                    ),
            )
            .child(Icon::new(AppIcon::Checkmark).size(ui(20.)).text_color(cx.theme().primary))
    }

    fn render_preview(&self, cx: &App) -> impl IntoElement + use<> {
        let typed = self.location.read(cx).value();
        let mut layout = self.request(PathBuf::from("/"), cx).layout();
        if let Some(adding) = &self.adding {
            let name = self.name.read(cx).value().to_string();
            layout.root = adding.root().to_path_buf();
            layout.solution_file = adding.solution_file.clone();
            layout.project_dir = layout.root.join(&name);
            layout.project_file = layout.project_dir.join(format!("{name}.csproj"));
        }
        let name_of = |path: &std::path::Path| {
            path.file_name().unwrap_or_default().to_string_lossy().into_owned()
        };
        let colors = accents(cx);
        let folder = |name| (AppIcon::Folder, colors.amber, name);
        let mut lines = vec![
            (0, folder(name_of(&layout.root))),
            (1, (AppIcon::Branches, colors.clay, name_of(&layout.solution_file))),
        ];
        let mut depth = 1;
        if layout.project_dir != layout.root {
            lines.push((1, folder(name_of(&layout.project_dir))));
            depth = 2;
        }
        lines.push((depth, (AppIcon::Project, colors.teal, name_of(&layout.project_file))));
        lines.push((depth, (AppIcon::DocumentText, colors.teal, "Program.cs".to_owned())));

        v_flex()
            .p_4()
            .bg(editor_background(cx))
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius_lg)
            .child(div().pb_1().truncate().text_color(cx.theme().muted_foreground).child(typed))
            .children(lines.into_iter().map(|(depth, (icon, color, name))| {
                h_flex()
                    .h(ui(28.))
                    .gap_2()
                    .pl(ui(depth as f32 * 20.))
                    .child(Icon::new(icon).text_color(color))
                    .child(div().min_w_0().truncate().child(name))
            }))
    }

    fn render_options(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let disabled = self.is_running();
        let option = |id: &'static str,
                      label: &'static str,
                      hint: &'static str,
                      checked: bool,
                      set: fn(&mut Self, bool),
                      cx: &mut Context<Self>| {
            v_flex()
                .child(
                    Checkbox::new(id).label(label).checked(checked).disabled(disabled).on_change(
                        cx.listener(move |this, checked: &bool, _, cx| {
                            set(this, *checked);
                            this.validate(cx);
                        }),
                    ),
                )
                .child(div().pl_6().text_xs().text_color(cx.theme().muted_foreground).child(hint))
        };
        let adding = self.adding.is_some();
        v_flex()
            .gap_4()
            .when(!adding, |options| {
                options.child(option(
                    "same-folder",
                    "Colocar a solução e o projeto na mesma pasta",
                    "A solução usa o nome do projeto",
                    self.same_folder,
                    |this, value| this.same_folder = value,
                    cx,
                ))
            })
            .child(option(
                "program-main",
                "Criar a classe Program com o método Main",
                "Sem marcar, o código começa direto no arquivo Program.cs",
                self.use_program_main,
                |this, value| this.use_program_main = value,
                cx,
            ))
            .child(option(
                "aot",
                "Preparar para Native AOT",
                "A publicação gera um executável que dispensa o .NET instalado",
                self.aot,
                |this, value| this.aot = value,
                cx,
            ))
    }

    fn render_sdk(&self, cx: &App) -> impl IntoElement + use<> {
        let text: SharedString = match &self.sdk {
            None => "Procurando o .NET SDK...".into(),
            Some(Ok(sdk)) => format!(".NET {}.0 (SDK {})", sdk.major, sdk.full).into(),
            Some(Err(_)) => "Não encontrado".into(),
        };
        let error = self.sdk.as_ref().and_then(|sdk| sdk.as_ref().err().cloned());
        field("Versão do .NET", div().child(text), error, cx)
    }

    fn render_status(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        match &self.status {
            CreateStatus::Idle => None,
            CreateStatus::Running(line) => Some(
                div()
                    .truncate()
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(cx.theme().muted_foreground)
                    .child(line.clone())
                    .into_any_element(),
            ),
            CreateStatus::Failed(message) => {
                Some(error_line(message.clone(), cx).into_any_element())
            }
        }
    }
}

fn error_line(message: SharedString, cx: &App) -> impl IntoElement + use<> {
    h_flex()
        .items_start()
        .gap_2()
        .text_color(cx.theme().danger)
        .child(Icon::new(AppIcon::Error).mt(ui(2.)))
        .child(div().flex_1().min_w_0().child(message))
}

fn field(
    label: &'static str,
    control: impl IntoElement,
    error: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .gap_1p5()
        .child(div().font_semibold().child(label))
        .child(control)
        .children(error.map(|error| error_line(error, cx)))
        .into_any_element()
}

impl Render for NewProjectView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.is_running();
        let heading = |text: &'static str| div().text_base().font_semibold().child(text);
        let input = |id: &'static str, label: &'static str, state: &Entity<InputState>, invalid| {
            InputGroup::new(SharedString::from(format!("{id}-group")))
                .input(Input::new(state).id(id).aria_label(label).disabled(running))
                .invalid(invalid)
                .bg(editor_background(cx))
        };
        let message = |error: Option<String>| error.map(SharedString::from);
        let name_error = message(self.errors.name.map(|error| error.to_string()));
        let location_error = message(self.errors.location.map(|error| error.to_string()));
        let solution_error = message(self.errors.solution.map(|error| error.to_string()));
        let adding = self.adding.as_ref().map(|adding| {
            let place = display_path(adding.root(), &self.home);
            let into = match &adding.folder {
                Some(folder) => format!(", na pasta de solução {folder}"),
                None => String::new(),
            };
            format!("Será adicionado à solução {}{into}, em {place}.", adding.solution_name())
        });

        v_flex().size_full().overflow_y_scrollbar().child(
            v_flex()
                .w_full()
                .max_w(ui(1120.))
                .mx_auto()
                .px_6()
                .py_8()
                .gap_8()
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            Button::new("back")
                                .ghost()
                                .icon(Icon::new(AppIcon::ArrowLeft))
                                .tooltip("Voltar ao início")
                                .accessibility_label("Voltar ao início")
                                .disabled(running)
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(NewProjectEvent::Cancel);
                                })),
                        )
                        .child(
                            div()
                                .text_size(ui(26.))
                                .line_height(relative(1.2))
                                .font_semibold()
                                .child(match adding {
                                    Some(_) => "Adicionar um projeto",
                                    None => "Criar um projeto",
                                }),
                        ),
                )
                .child(
                    h_flex()
                        .items_start()
                        .flex_wrap()
                        .gap_12()
                        .child(
                            v_flex()
                                .w(ui(400.))
                                .gap_3()
                                .child(heading("Modelo"))
                                .child(self.render_template(cx))
                                .child(div().mt_4().child(heading("O que será criado")))
                                .child(self.render_preview(cx)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(ui(400.))
                                .gap_5()
                                .child(heading("Configuração"))
                                .child(field(
                                    "Nome do projeto",
                                    input(
                                        "name",
                                        "Nome do projeto",
                                        &self.name,
                                        name_error.is_some(),
                                    ),
                                    name_error,
                                    cx,
                                ))
                                .children(adding.clone().map(|text| {
                                    h_flex()
                                        .gap_2()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(
                                            Icon::new(AppIcon::Branches)
                                                .text_color(accents(cx).clay),
                                        )
                                        .child(div().flex_1().min_w_0().child(text))
                                }))
                                .when(adding.is_none(), |form| {
                                    form.child(field(
                                        "Local",
                                        h_flex()
                                            .gap_2()
                                            .child(div().flex_1().min_w_0().child(input(
                                                "location",
                                                "Local",
                                                &self.location,
                                                location_error.is_some(),
                                            )))
                                            .child(
                                                Button::new("browse")
                                                    .outline()
                                                    .icon(
                                                        Icon::new(AppIcon::FolderOpen)
                                                            .text_color(accents(cx).amber),
                                                    )
                                                    .tooltip("Procurar pasta")
                                                    .accessibility_label("Procurar pasta")
                                                    .disabled(running)
                                                    .on_click(cx.listener(|_, _, _, cx| {
                                                        cx.emit(NewProjectEvent::Browse);
                                                    })),
                                            ),
                                        location_error,
                                        cx,
                                    ))
                                })
                                .when(!self.same_folder && adding.is_none(), |form| {
                                    form.child(field(
                                        "Nome da solução",
                                        input(
                                            "solution",
                                            "Nome da solução",
                                            &self.solution,
                                            solution_error.is_some(),
                                        ),
                                        solution_error,
                                        cx,
                                    ))
                                })
                                .child(self.render_options(cx))
                                .child(self.render_sdk(cx))
                                .children(self.render_status(cx))
                                .child(
                                    h_flex()
                                        .justify_end()
                                        .gap_3()
                                        .child(
                                            Button::new("cancel")
                                                .outline()
                                                .label("Cancelar")
                                                .disabled(running)
                                                .on_click(cx.listener(|_, _, _, cx| {
                                                    cx.emit(NewProjectEvent::Cancel);
                                                })),
                                        )
                                        .child(
                                            Button::new("create")
                                                .primary()
                                                .label(match (running, adding.is_some()) {
                                                    (true, _) => "Criando...",
                                                    (false, true) => "Adicionar projeto",
                                                    (false, false) => "Criar projeto",
                                                })
                                                .loading(running)
                                                .disabled(!self.can_create())
                                                .on_click(
                                                    cx.listener(|this, _, _, cx| this.submit(cx)),
                                                ),
                                        ),
                                ),
                        ),
                ),
        )
    }
}
