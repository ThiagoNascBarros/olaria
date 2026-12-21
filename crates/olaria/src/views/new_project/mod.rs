//! "Criar um novo projeto" in the three steps of Visual Studio: choose the template, configure the
//! name and the place, then the additional information that the template declares. Only shows
//! data and emits events.

mod configure;
mod options;
mod pick;

use std::path::PathBuf;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString, Styled as _, Subscription,
    Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div, relative,
};
use olaria_core::dotnet::{
    SdkVersion,
    project::{LocationError, NameError, NewProject, parse_location, validate_name},
    templates::{
        Template, Values,
        catalog::{Match, Query},
        instantiate::TemplateChoice,
        recent::RecentTemplate,
    },
};

use crate::{
    assets::AppIcon,
    theme::{accents, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewProjectEvent {
    Cancel,
    /// Choose the folder in the system picker.
    Browse,
    Create(NewProject),
    /// What `dotnet new --dry-run` lists for this request is needed in [`NewProjectView::set_dry_run`].
    DryRun(NewProject),
    Pin {
        identity: String,
        pinned: bool,
    },
    ForgetRecent(String),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Pick,
    Configure,
    Options,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Errors {
    name: Option<NameError>,
    location: Option<LocationError>,
    solution: Option<NameError>,
}

/// The templates of the SDK, or why they could not be read.
type Catalog = Option<Result<Vec<Template>, SharedString>>;

pub struct NewProjectView {
    home: PathBuf,
    step: Step,
    // Step 1.
    catalog: Catalog,
    recents: Vec<RecentTemplate>,
    query: Query,
    search: Entity<InputState>,
    shown: Vec<Match>,
    /// Index into the catalog.
    selected: Option<usize>,
    // Step 2.
    name: Entity<InputState>,
    location: Entity<InputState>,
    solution: Entity<InputState>,
    /// While `false`, the project name follows the template.
    name_edited: bool,
    /// While `false`, the solution name follows the project name.
    solution_edited: bool,
    same_folder: bool,
    dry_run: Option<(String, Result<Vec<String>, SharedString>)>,
    /// Name to put in the field at the next render, which has the window.
    pending_name: Option<String>,
    /// The step changed: its first field gets the focus at the next render.
    focus_step: bool,
    /// Last names put in the fields by the program, to tell them from typing.
    suggested: String,
    suggested_solution: String,
    // Step 3.
    values: Values,
    sdk: Option<Result<SdkVersion, SharedString>>,
    errors: Errors,
    status: CreateStatus,
    adding: Option<AddTo>,
    focus: gpui_kit::FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<NewProjectEvent> for NewProjectView {}

impl NewProjectView {
    pub fn new(home: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input =
            |text: &str| cx.new(|cx| InputState::new(window, cx).default_value(text.to_owned()));
        let (name, location, solution) =
            (input("ConsoleApp1"), input("~/projetos"), input("ConsoleApp1"));
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Pesquisar modelos (Alt+S)").clean_on_escape()
        });
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, search, event, _, cx| match event {
                InputEvent::Change => {
                    this.query.text = search.read(cx).value().to_string();
                    this.refilter(cx);
                }
                InputEvent::PressEnter { .. } => this.next(cx),
                InputEvent::Focus | InputEvent::Blur => {}
            }),
            cx.subscribe_in(&name, window, |this, name, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = name.read(cx).value();
                    // The name put by the template is not the user typing.
                    this.name_edited |= *value != *this.suggested;
                    if !this.solution_edited {
                        this.suggested_solution = value.to_string();
                        this.solution
                            .update(cx, |solution, cx| solution.set_value(value, window, cx));
                    }
                }
                this.on_input(event, cx);
            }),
            cx.subscribe_in(&location, window, |this, _, event, _, cx| this.on_input(event, cx)),
            cx.subscribe_in(&solution, window, |this, solution, event, _, cx| {
                let value = solution.read(cx).value();
                this.solution_edited |=
                    matches!(event, InputEvent::Change) && *value != *this.suggested_solution;
                this.on_input(event, cx);
            }),
        ];
        Self {
            home,
            step: Step::Pick,
            catalog: None,
            recents: Vec::new(),
            query: Query::default(),
            search,
            shown: Vec::new(),
            selected: None,
            name,
            location,
            solution,
            name_edited: false,
            solution_edited: false,
            same_folder: false,
            dry_run: None,
            pending_name: None,
            focus_step: false,
            suggested: "ConsoleApp1".into(),
            suggested_solution: "ConsoleApp1".into(),
            values: Values::new(),
            sdk: None,
            errors: Errors::default(),
            status: CreateStatus::Idle,
            adding: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn step(&self) -> Step {
        self.step
    }

    pub fn set_sdk(&mut self, sdk: Result<SdkVersion, SharedString>, cx: &mut Context<Self>) {
        self.sdk = Some(sdk);
        if let Some(template) = self.template().cloned() {
            self.values = self.defaults(&template);
        }
        cx.notify();
    }

    pub fn set_location(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = super::display_path(path, &self.home);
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

    pub fn template(&self) -> Option<&Template> {
        let templates = self.catalog.as_ref()?.as_ref().ok()?;
        templates.get(self.selected?)
    }

    fn is_running(&self) -> bool {
        matches!(self.status, CreateStatus::Running(_))
    }

    fn can_create(&self) -> bool {
        self.errors == Errors::default()
            && !self.is_running()
            && matches!(self.sdk, Some(Ok(_)))
            && self.template().is_some()
    }

    fn on_input(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Change => {
                self.validate(cx);
                self.ask_dry_run(cx);
            }
            InputEvent::PressEnter { .. } => self.next(cx),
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

    /// Next step, or create on the last one. Like "Próximo" in Visual Studio.
    pub fn next(&mut self, cx: &mut Context<Self>) {
        self.focus_step = true;
        match self.step {
            Step::Pick if self.template().is_some() => {
                self.step = Step::Configure;
                self.validate(cx);
                self.ask_dry_run(cx);
            }
            Step::Pick => {}
            Step::Configure => {
                self.validate(cx);
                if self.errors == Errors::default() {
                    self.step = Step::Options;
                }
            }
            Step::Options => self.submit(cx),
        }
        cx.notify();
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.is_running() {
            return;
        }
        self.focus_step = true;
        match self.step {
            Step::Pick => cx.emit(NewProjectEvent::Cancel),
            Step::Configure => self.step = Step::Pick,
            Step::Options => self.step = Step::Configure,
        }
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        self.validate(cx);
        if !self.can_create() {
            return;
        }
        let Some(location) = self.location(cx) else { return };
        if let Some(request) = self.request(location, cx) {
            cx.emit(NewProjectEvent::Create(request));
        }
    }

    fn request(&self, location: PathBuf, cx: &App) -> Option<NewProject> {
        let template = self.template()?;
        let name = self.name.read(cx).value().to_string();
        let solution = self.solution.read(cx).value();
        Some(NewProject {
            template: TemplateChoice::new(template, &self.values, &name),
            name,
            location,
            solution: (!self.same_folder).then(|| solution.into()),
        })
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        match keys.key.as_str() {
            "s" if keys.modifiers.alt && self.step == Step::Pick => {
                self.search.update(cx, |search, cx| search.focus(window, cx));
            }
            "escape" if !(self.step == Step::Pick && !self.query.text.is_empty()) => {
                self.back(cx);
            }
            "up" | "down" if self.step == Step::Pick => {
                self.move_selection(keys.key == "down", cx);
            }
            // In the search box, Enter already arrives as `PressEnter`.
            "enter" if self.step == Step::Pick && !self.search_focused(window, cx) => self.next(cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl NewProjectView {
    fn search_focused(&self, window: &Window, cx: &App) -> bool {
        use gpui_kit::Focusable as _;
        self.search.read(cx).focus_handle(cx).is_focused(window)
    }
}

/// Chips under the template name, as Visual Studio shows them.
fn chips(template: &Template, cx: &App) -> AnyElement {
    let colors = accents(cx);
    let chip = |text: SharedString, color| {
        div()
            .flex_none()
            .px_2()
            .rounded(ui(4.))
            .border_1()
            .border_color(cx.theme().border)
            .text_xs()
            .text_color(color)
            .child(text)
    };
    let muted = cx.theme().muted_foreground;
    let language = template.language.label();
    h_flex()
        .flex_wrap()
        .gap_1()
        .when_some((!language.is_empty()).then_some(language), |row, language| {
            row.child(chip(language.into(), colors.teal))
        })
        .children(template.platforms.iter().map(|platform| chip(platform.label().into(), muted)))
        .when(
            !template.platforms.iter().any(|p| p.label() == template.project_type.label()),
            |row| row.child(chip(template.project_type.label().into(), muted)),
        )
        .into_any_element()
}

use gpui_kit::prelude::FluentBuilder as _;

/// The Fluent icon closest to the one Visual Studio shows for the kind of project.
fn icon_for(template: &Template) -> AppIcon {
    use olaria_core::dotnet::templates::ProjectType;
    match template.project_type {
        ProjectType::Console => AppIcon::Console,
        ProjectType::Web => AppIcon::Globe,
        ProjectType::Library => AppIcon::Library,
        ProjectType::Test => AppIcon::Beaker,
        ProjectType::Desktop => AppIcon::Desktop,
        ProjectType::Service | ProjectType::Cloud => AppIcon::Server,
        ProjectType::Games | ProjectType::Other => AppIcon::Puzzle,
    }
}

impl Render for NewProjectView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(name) = self.pending_name.take() {
            self.suggested = name.clone();
            self.name.update(cx, |input, cx| input.set_value(name, window, cx));
            self.validate(cx);
        }
        if std::mem::take(&mut self.focus_step) {
            match self.step {
                Step::Pick => self.focus_search(window, cx),
                Step::Configure => self.focus_name(window, cx),
                Step::Options => window.focus(&self.focus, cx),
            }
        }
        let running = self.is_running();
        let title = match (self.step, self.adding.is_some()) {
            (Step::Pick, false) => "Criar um novo projeto",
            (Step::Pick, true) => "Adicionar um novo projeto",
            (Step::Configure, _) => "Configurar seu novo projeto",
            (Step::Options, _) => "Informações adicionais",
        };
        let body = match self.step {
            Step::Pick => self.render_pick(cx),
            Step::Configure => self.render_configure(cx),
            Step::Options => self.render_options(cx),
        };
        let can_go_on = match self.step {
            Step::Pick => self.template().is_some(),
            Step::Configure => self.errors == Errors::default(),
            Step::Options => self.can_create(),
        };
        let next_label = match (self.step, running, self.adding.is_some()) {
            (Step::Options, true, _) => "Criando...",
            (Step::Options, false, false) => "Criar",
            (Step::Options, false, true) => "Adicionar",
            _ => "Próximo",
        };

        v_flex()
            .id("new-project")
            .track_focus(&self.focus)
            .size_full()
            .capture_key_down(cx.listener(Self::on_key))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .max_w(ui(1280.))
                    .mx_auto()
                    .px_8()
                    .pt_8()
                    .gap_6()
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                Button::new("back")
                                    .ghost()
                                    .icon(Icon::new(AppIcon::ArrowLeft))
                                    .tooltip("Voltar")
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
                                    .child(title),
                            ),
                    )
                    .child(v_flex().flex_1().min_h_0().child(body).overflow_y_scrollbar()),
            )
            .child(
                h_flex()
                    .w_full()
                    .max_w(ui(1280.))
                    .mx_auto()
                    .px_8()
                    .py_5()
                    .justify_end()
                    .gap_3()
                    .child(
                        Button::new("step-back")
                            .outline()
                            .label("Voltar")
                            .disabled(running || self.step == Step::Pick)
                            .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                    )
                    .child(
                        Button::new("step-next")
                            .primary()
                            .label(next_label)
                            .loading(running)
                            .disabled(!can_go_on)
                            .on_click(cx.listener(|this, _, _, cx| this.next(cx))),
                    ),
            )
    }
}
