//! Tool windows at any side, among the documents or in a window of their own (OLARIA-095).
#![allow(dead_code, reason = "cada arquivo de teste usa só parte do módulo comum")]
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

mod common;

use common::Ui;
use gpui_kit::{
    AnyWindowHandle, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput,
    Point, point, px,
    test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _},
};
use olaria::{
    actions::{CloseSolution, ResetWindowLayout, ToggleExplorer, ToggleOutput},
    views::editor::ToolPlace,
};
use olaria_core::config::window_layout::Side;

const EXPLORER: &str = "Soluções";

impl Ui {
    fn with_project(&mut self) {
        self.start_new_project();
        self.fill("name", "Loja.Cli");
        self.fill("solution", "Loja");
        self.finish_new_project();
        self.park_pointer();
    }

    fn with_project_open(&mut self) {
        let folder = self.home.join("projetos/Loja");
        let mut files = std::fs::read_dir(folder).unwrap().flatten().map(|file| file.path());
        let solution =
            files.find(|it| it.extension().is_some_and(|it| it == "slnx" || it == "sln"));
        self.open_solution(solution.unwrap());
        self.settle();
    }

    fn place(&mut self, tool: &str) -> ToolPlace {
        self.read_editor(|editor, cx| editor.place_of(tool, cx)).unwrap()
    }

    fn window_of(&mut self, tool: &str) -> Option<AnyWindowHandle> {
        self.read_editor(|editor, _| editor.floating_window(tool))
    }

    /// Where the tab of a tool is. Its name may also be a title inside of it.
    fn tab(&mut self, name: &str) -> Point<Pixels> {
        self.with(|window, _| {
            let found = window.find_all_by_label(name);
            let tab = found.iter().find(|it| it.role() == Some(gpui_kit::Role::Tab));
            tab.unwrap_or_else(|| panic!("sem a aba {name}")).bounds().center()
        })
    }

    fn tool_menu(&mut self, name: &str, item: &str) {
        let tab = self.tab(name);
        self.right_click_at(tab);
        self.click(item);
    }

    fn windows(&mut self) -> usize {
        self.cx.update(|cx| cx.windows().len())
    }

    /// Clicks inside another window.
    fn click_in(&mut self, window: AnyWindowHandle, label: &str) {
        self.cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let position = window.find_by_label(label).bounds().center();
                let button = MouseButton::Left;
                let down =
                    MouseDownEvent { button, position, click_count: 1, ..Default::default() };
                window.dispatch_event(PlatformInput::MouseDown(down), cx);
                let up = MouseUpEvent { button, position, click_count: 1, ..Default::default() };
                window.dispatch_event(PlatformInput::MouseUp(up), cx);
            })
            .unwrap();
        self.settle();
    }

    fn ctrl_double_click(&mut self, position: Point<Pixels>) {
        self.with(|window, cx| {
            window.pointer_move(position, None, cx);
            for click_count in 1..=2 {
                let (button, modifiers) = (MouseButton::Left, Modifiers::control());
                let down =
                    MouseDownEvent { button, position, modifiers, click_count, first_mouse: false };
                window.dispatch_event(PlatformInput::MouseDown(down), cx);
                let up = MouseUpEvent { button, position, modifiers, click_count };
                window.dispatch_event(PlatformInput::MouseUp(up), cx);
            }
        });
        self.settle();
    }
}

#[test]
fn a_tool_is_dragged_to_the_left_and_stays_there() {
    let mut ui = Ui::new();
    ui.with_project();
    assert_eq!(ui.place("explorer"), ToolPlace::Side(Side::Right));
    let tab = ui.tab(EXPLORER);
    assert!(f32::from(tab.x) > 900.);

    // The guides show where it can go only while it moves.
    assert!(!ui.shows("Soltar à esquerda"));
    ui.drag_to(tab, tab - point(px(300.), px(-200.)));
    assert!(ui.shows("Soltar à esquerda") && ui.shows("Soltar embaixo"));
    let guide = ui.bounds("Soltar à esquerda").center();
    ui.with(|window, cx| {
        window.pointer_move(guide, Some(MouseButton::Left), cx);
        window.pointer_move(guide + point(px(2.), px(2.)), Some(MouseButton::Left), cx);
    });
    ui.shot("954-painel-guias");
    ui.with(|window, cx| {
        let button = MouseButton::Left;
        let up = MouseUpEvent { button, position: guide, click_count: 1, ..Default::default() };
        window.dispatch_event(PlatformInput::MouseUp(up), cx);
    });
    ui.settle();
    assert_eq!(ui.place("explorer"), ToolPlace::Side(Side::Left));
    assert!(!ui.shows("Soltar à esquerda"));
    assert!(f32::from(ui.tab(EXPLORER).x) < 300.);
    ui.park_pointer();
    ui.shot("955-painel-esquerda");

    // Exibir › Gerenciador de soluções follows it.
    ui.act(ToggleExplorer);
    assert!(!ui.shows("Dependências"));
    ui.act(ToggleExplorer);
    assert!(ui.shows("Dependências"));

    ui.settle();
    assert_eq!(ui.window_layout().tools_at(Side::Left), ["explorer"]);
    let mut ui = ui.crash_and_reopen();
    ui.with_project_open();
    assert_eq!(ui.place("explorer"), ToolPlace::Side(Side::Left));
    assert_eq!(ui.place("git"), ToolPlace::Side(Side::Right));

    ui.act(ResetWindowLayout);
    assert_eq!(ui.place("explorer"), ToolPlace::Side(Side::Right));
    assert!(ui.shows("Dependências"));
}

#[test]
fn a_tool_floats_in_its_own_window_and_comes_back() {
    let mut ui = Ui::new();
    ui.with_project();
    ui.tool_menu(EXPLORER, "Encaixar à esquerda");
    ui.tool_menu(EXPLORER, "Flutuar");
    assert_eq!(ui.place("explorer"), ToolPlace::Floating);
    assert_eq!(ui.windows(), 2);
    ui.shot("956-painel-flutuante-principal");
    let floating = ui.window_of("explorer").unwrap();
    ui.shot_of(floating, "957-painel-flutuante");

    // It goes back to the side it left.
    ui.click_in(floating, "Encaixar");
    assert_eq!((ui.place("explorer"), ui.windows()), (ToolPlace::Side(Side::Left), 1));

    // `Ctrl+duplo clique` floats it too, and closing the window hides it.
    let tab = ui.tab(EXPLORER);
    ui.ctrl_double_click(tab);
    assert_eq!(ui.place("explorer"), ToolPlace::Floating);
    let floating = ui.window_of("explorer").unwrap();
    ui.cx.update_window(floating, |_, window, _| window.remove_window()).unwrap();
    ui.settle();
    assert_eq!(ui.place("explorer"), ToolPlace::Hidden);

    // It returns as a window; the shortcut hides it again.
    ui.act(ToggleExplorer);
    assert_eq!((ui.place("explorer"), ui.windows()), (ToolPlace::Floating, 2));
    ui.settle();

    // The next run opens it there, and it closes with the main window.
    let mut ui = ui.crash_and_reopen();
    ui.with_project_open();
    assert_eq!((ui.place("explorer"), ui.windows()), (ToolPlace::Floating, 2));
    ui.act(ResetWindowLayout);
    assert_eq!((ui.place("explorer"), ui.windows()), (ToolPlace::Side(Side::Right), 1));
    ui.tool_menu("Saída", "Flutuar");
    assert_eq!(ui.windows(), 2);
    // Another solution has its own tools, in the same places.
    ui.act(CloseSolution);
    assert_eq!(ui.windows(), 1);
    ui.with_project_open();
    assert_eq!((ui.place("output"), ui.windows()), (ToolPlace::Floating, 2));
    let window = ui.window;
    ui.cx.update_window(window, |_, window, _| window.remove_window()).unwrap();
    ui.cx.run_until_parked();
    assert_eq!(ui.windows(), 0);
}

#[test]
fn a_tool_dropped_outside_the_window_floats() {
    let mut ui = Ui::new();
    ui.with_project();
    let tab = ui.tab(EXPLORER);
    ui.drag_between(tab, point(px(1700.), px(300.)));
    assert_eq!((ui.place("explorer"), ui.windows()), (ToolPlace::Floating, 2));
}

#[test]
fn every_tool_can_be_hidden_docked_as_a_document_and_brought_back() {
    let mut ui = Ui::new();
    ui.with_project();
    ui.tool_menu("Saída", "Ocultar");
    assert_eq!(ui.place("output"), ToolPlace::Hidden);
    ui.act(ToggleOutput);
    assert_eq!(ui.place("output"), ToolPlace::Side(Side::Bottom));

    ui.tool_menu("Saída", "Encaixar como documento");
    assert_eq!(ui.place("output"), ToolPlace::Document);
    ui.shot("958-painel-documento");
    ui.tool_menu("Saída", "Encaixar à direita");
    assert_eq!(ui.place("output"), ToolPlace::Side(Side::Right));

    // The last tool of a side takes the side with it.
    for tool in ["Saída", "Soluções", "Git", "Testes"] {
        ui.tool_menu(tool, "Encaixar embaixo");
    }
    ui.shot("959-painel-embaixo");
    for tool in ["output", "explorer", "git", "tests"] {
        assert_eq!(ui.place(tool), ToolPlace::Side(Side::Bottom));
    }
}

#[test]
fn a_small_window_still_shows_everything() {
    let mut ui = Ui::new();
    ui.with_project();
    ui.double_click("Program.cs");
    for (name, width, height) in
        [("960-janela-media", 960., 640.), ("961-janela-pequena", 720., 520.)]
    {
        ui.resize(width, height);
        ui.shot(name);
        let tab = ui.tab(EXPLORER);
        assert!(f32::from(tab.x) < width && f32::from(tab.y) < height);
    }
}
