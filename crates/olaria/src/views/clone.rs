//! "Clonar um repositório" (OLARIA-061), in the start screen: the address, the folder and the
//! progress. Only shows data and emits events.

use std::path::{Path, PathBuf};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
};
use olaria_core::{
    dotnet::project::parse_location,
    vcs::git::{check_address, default_clone_folder, name_from_address},
};

use super::{connection::ConnectionView, display_path};
use crate::{
    assets::AppIcon,
    theme::{accents, editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloneEvent {
    Clone {
        address: String,
        folder: PathBuf,
    },
    /// Choose the folder in the system picker.
    Browse,
    Back,
    /// One of the solutions found, or the folder.
    Open(PathBuf),
}

/// What was cloned, when there is more than one solution to choose from.
struct Cloned {
    folder: PathBuf,
    solutions: Vec<PathBuf>,
}

pub struct CloneView {
    home: PathBuf,
    address: Entity<InputState>,
    folder: Entity<InputState>,
    /// Where new clones go; the name comes from the address.
    parent: PathBuf,
    /// The folder the address suggested. While the field has it, it follows the address.
    suggested: String,
    /// Whether the user tried to clone, which is when what is missing shows.
    tried: bool,
    problem: Option<SharedString>,
    is_running: bool,
    cloned: Option<Cloned>,
    connection: Entity<ConnectionView>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<CloneEvent> for CloneView {}

impl CloneView {
    pub fn new(
        home: PathBuf,
        connection: Entity<ConnectionView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://github.com/usuario/repositorio.git")
        });
        let parent = default_clone_folder(&home);
        let suggested = display_path(&parent, &home);
        let folder = cx.new(|cx| InputState::new(window, cx).default_value(suggested.clone()));
        let subscriptions = [
            cx.subscribe_in(&address, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.suggest(window, cx);
                }
                this.on_input(event, cx);
            }),
            cx.subscribe_in(&folder, window, |this, _, event: &InputEvent, _, cx| {
                this.on_input(event, cx);
            }),
        ];
        address.update(cx, |address, cx| address.focus(window, cx));
        Self {
            home,
            address,
            folder,
            parent,
            suggested,
            tried: false,
            problem: None,
            is_running: false,
            cloned: None,
            connection,
            _subscriptions: subscriptions,
        }
    }

    pub fn is_running(&self) -> bool {
        self.is_running
    }

    /// The folder follows the address until the user writes another.
    fn suggest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if *self.folder.read(cx).value() != *self.suggested {
            return;
        }
        let address = self.address.read(cx).value();
        let folder = match name_from_address(&address) {
            Some(name) => self.parent.join(name),
            None => self.parent.clone(),
        };
        self.suggested = display_path(&folder, &self.home);
        let text = self.suggested.clone();
        self.folder.update(cx, |folder, cx| folder.set_value(text, window, cx));
    }

    /// The folder chosen in the picker, where the clone gets a folder of its own.
    pub fn set_parent(&mut self, parent: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.parent = parent.to_path_buf();
        self.suggested = self.folder.read(cx).value().to_string();
        self.suggest(window, cx);
    }

    fn on_input(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        match event {
            InputEvent::Change => {
                self.problem = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => self.submit(cx),
            InputEvent::Focus | InputEvent::Blur => {}
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        self.tried = true;
        cx.notify();
        if self.is_running || self.address_problem(cx).is_some() {
            return;
        }
        let address = self.address.read(cx).value().trim().to_owned();
        match parse_location(&self.folder.read(cx).value(), &self.home) {
            Ok(folder) => cx.emit(CloneEvent::Clone { address, folder }),
            Err(error) => self.problem = Some(error.to_string().into()),
        }
    }

    fn address_problem(&self, cx: &App) -> Option<&'static str> {
        check_address(&self.address.read(cx).value()).err()
    }

    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.is_running = true;
        self.problem = None;
        cx.notify();
    }

    /// The clone stopped; `None` if it was the user who stopped it.
    pub fn fail(&mut self, problem: Option<String>, cx: &mut Context<Self>) {
        self.is_running = false;
        self.problem = problem.map(Into::into);
        cx.notify();
    }

    pub fn choose(&mut self, folder: PathBuf, solutions: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.is_running = false;
        self.cloned = Some(Cloned { folder, solutions });
        cx.notify();
    }

    fn render_field(
        &self,
        label: &'static str,
        input: AnyElement,
        problem: Option<SharedString>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        v_flex().gap_1().child(div().font_semibold().child(label)).child(input).children(
            problem.map(|problem| {
                div()
                    .id("clone-problem")
                    .aria_label(problem.clone())
                    .text_color(cx.theme().danger)
                    .child(problem)
                    .test_support()
            }),
        )
    }

    fn render_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let address_problem = self.address_problem(cx).filter(|_| self.tried).map(Into::into);
        let is_running = self.is_running;
        let address = Input::new(&self.address)
            .id("clone-address")
            .aria_label("Endereço do repositório")
            .bg(editor_background(cx))
            .disabled(is_running);
        let folder = Input::new(&self.folder)
            .id("clone-folder")
            .aria_label("Pasta do clone")
            .bg(editor_background(cx))
            .disabled(is_running);
        let folder = h_flex().gap_2().child(div().flex_1().child(folder)).child(
            Button::new("clone-browse")
                .outline()
                .label("Procurar...")
                .disabled(is_running)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(CloneEvent::Browse))),
        );
        let actions = h_flex()
            .gap_2()
            .child(
                Button::new("clone")
                    .primary()
                    .label("Clonar")
                    .disabled(is_running)
                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
            )
            .child(
                Button::new("clone-back")
                    .ghost()
                    .label("Voltar")
                    .disabled(is_running)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(CloneEvent::Back))),
            );
        v_flex()
            .gap_5()
            .child(self.render_field(
                "Local do repositório",
                address.into_any_element(),
                address_problem,
                cx,
            ))
            .child(self.render_field(
                "Caminho",
                folder.into_any_element(),
                self.problem.clone(),
                cx,
            ))
            .child(actions)
            .children(is_running.then(|| self.connection.clone()))
            .into_any_element()
    }

    fn render_solutions(&self, cloned: &Cloned, cx: &mut Context<Self>) -> AnyElement {
        let colors = accents(cx);
        let option = |id: usize, icon, color, label: String, path: PathBuf| {
            Button::new(("cloned", id))
                .ghost()
                .w_full()
                .h(ui(40.))
                .px_3()
                .accessibility_label(format!("Abrir {label}"))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(CloneEvent::Open(path.clone()))))
                .child(
                    h_flex()
                        .size_full()
                        .gap_3()
                        .child(Icon::new(icon).size(ui(18.)).text_color(color))
                        .child(div().truncate().child(label)),
                )
        };
        let solutions = cloned.solutions.iter().enumerate().map(|(index, path)| {
            let name = path.strip_prefix(&cloned.folder).unwrap_or(path).display().to_string();
            option(index, AppIcon::Branches, colors.clay, name, path.clone())
        });
        v_flex()
            .gap_1()
            .child(
                div()
                    .pb_2()
                    .text_color(cx.theme().muted_foreground)
                    .child("O repositório foi clonado e tem mais de uma solução. Qual abrir?"),
            )
            .children(solutions.collect::<Vec<_>>())
            .child(option(
                cloned.solutions.len(),
                AppIcon::Folder,
                colors.amber,
                "Só a pasta".into(),
                cloned.folder.clone(),
            ))
            .into_any_element()
    }
}

impl Render for CloneView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.cloned {
            Some(cloned) => self.render_solutions(cloned, cx),
            None => self.render_form(cx),
        };
        v_flex()
            .w_full()
            .max_w(ui(640.))
            .gap_5()
            .child(div().text_lg().font_semibold().child("Clonar um repositório"))
            .child(content)
    }
}
