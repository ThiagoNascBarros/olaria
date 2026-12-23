//! The menu of a row. It opens at once, and gets what the C# server offers when it answers.

use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, DismissEvent, Entity, Focusable as _,
    InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels, Point, Subscription,
    WeakEntity, Window, anchored,
    component::menu::{PopupMenu, PopupMenuItem},
    deferred, div, px,
};
use olaria_core::language::{
    problem::Problem,
    problem_actions::{FixScope, Offers},
    style_catalog::Severity,
};
use serde_json::Value;

use super::{ProblemsEvent, ProblemsPanel};

pub(super) struct OpenMenu {
    problem: Problem,
    at: Point<Pixels>,
    menu: Entity<PopupMenu>,
    _subscription: Subscription,
}

/// In the order of Visual Studio.
const SEVERITIES: [(&str, Severity); 5] = [
    ("Nenhuma", Severity::None),
    ("Silenciosa", Severity::Silent),
    ("Sugestão", Severity::Suggestion),
    ("Aviso", Severity::Warning),
    ("Erro", Severity::Error),
];

impl ProblemsPanel {
    pub(super) fn open_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(problem) = self.selected.and_then(|index| self.shown.rows.get(index)).cloned()
        else {
            return;
        };
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            basic(menu, &problem)
                .separator()
                .item(PopupMenuItem::new("Consultando o C#...").disabled(true))
        });
        let subscription =
            cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, window, cx| {
                // Another one may be open by the time this one says it closed.
                if this.menu.as_ref().is_some_and(|open| open.menu == *menu) {
                    this.menu = None;
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                }
            });
        // The click is still going to focus the panel.
        let focus = menu.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        self.menu =
            Some(OpenMenu { problem: problem.clone(), at, menu, _subscription: subscription });
        cx.emit(ProblemsEvent::Ask(problem));
        cx.notify();
    }

    /// What the server can do about `problem`, whose menu may have closed meanwhile.
    pub fn offer(
        &mut self,
        problem: &Problem,
        offers: Offers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.menu.as_ref().filter(|open| open.problem == *problem) else { return };
        let this = cx.weak_entity();
        let problem = problem.clone();
        open.menu.update(cx, |menu, cx| {
            menu.rebuild(window, cx, |menu, window, cx| {
                complete(basic(menu, &problem), &problem, offers, this, window, cx)
            });
        });
    }

    pub(super) fn render_menu(&self) -> Option<AnyElement> {
        let open = self.menu.as_ref()?;
        let menu = div().occlude().child(open.menu.clone());
        let anchored = anchored().position(open.at).snap_to_window_with_margin(px(8.)).child(menu);
        Some(deferred(anchored).with_priority(1).into_any_element())
    }
}

/// What needs no server.
fn basic(menu: PopupMenu, problem: &Problem) -> PopupMenu {
    let copied = problem.copied();
    let menu = menu.item(PopupMenuItem::new("Copiar").on_click(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
    }));
    match problem.help_url() {
        Some(page) => menu.item(
            PopupMenuItem::new("Mostrar Ajuda de Erro")
                .on_click(move |_, _, cx| cx.open_url(&page)),
        ),
        None => menu,
    }
}

fn complete(
    mut menu: PopupMenu,
    problem: &Problem,
    offers: Offers,
    this: WeakEntity<ProblemsPanel>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let item = move |label: &str, event: ProblemsEvent| {
        let this = this.clone();
        PopupMenuItem::new(label.to_owned()).on_click(move |_, _, cx: &mut App| {
            this.update(cx, |_, cx| cx.emit(event.clone())).ok();
        })
    };
    menu = menu.separator();
    let places = [("Na Origem", &offers.in_source), ("No Arquivo de Supressão", &offers.in_file)];
    let places: Vec<(&str, Value)> =
        places.into_iter().filter_map(|(label, action)| Some((label, action.clone()?))).collect();
    if !places.is_empty() {
        let item = item.clone();
        menu = menu.submenu("Suprimir", window, cx, move |menu, _, _| {
            places.iter().fold(menu, |menu, (label, action)| {
                menu.item(item(label, ProblemsEvent::Suppress(action.clone())))
            })
        });
    }
    if offers.severity {
        let (item, problem) = (item.clone(), problem.clone());
        menu = menu.submenu("Definir severidade", window, cx, move |menu, _, _| {
            SEVERITIES.iter().fold(menu, |menu, (label, severity)| {
                menu.item(item(label, ProblemsEvent::SetSeverity(problem.clone(), *severity)))
            })
        });
    }
    if let Some(title) = offers.fix_title().map(str::to_owned) {
        menu = menu.submenu("Corrigir todos", window, cx, move |menu, _, _| {
            FixScope::ALL.iter().fold(menu, |menu, scope| match offers.fix_all(*scope) {
                Some(params) => menu
                    .item(item(scope.label(), ProblemsEvent::FixAll(title.clone().into(), params))),
                None => menu,
            })
        });
    }
    menu
}
