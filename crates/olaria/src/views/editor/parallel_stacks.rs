//! "Pilhas Paralelas": the stacks of all threads in one drawing (OLARIA-053).

use gpui_kit::{
    App, ClickEvent, Context, Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Point, Render,
    ScrollEvent, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        tooltip::Tooltip,
        v_flex,
    },
    div, point,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::debug::parallel_stacks::{Area, Call, Group, layout, links, merge};

use crate::{
    assets::AppIcon,
    integrations::debugger::{Debugger, ThreadKey},
    theme::{accents, editor_background, ui_px},
};

/// Sizes of the drawing, in the scale of the interface.
const TEXT: f32 = 12.;
const ROW: f32 = 22.;
const GAP: f32 = 36.;
const MARGIN: f32 = 24.;
/// Room of the arrow, before the name.
const ARROW: f32 = 20.;
const ZOOMS: std::ops::RangeInclusive<f32> = 0.4..=2.5;

pub struct ParallelStacksPanel {
    debugger: Entity<Debugger>,
    zoom: f32,
    /// How far the drawing was dragged.
    offset: Point<Pixels>,
    dragging: Option<Point<Pixels>>,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl gpui_kit::EventEmitter<PanelEvent> for ParallelStacksPanel {}

impl ParallelStacksPanel {
    pub fn new(debugger: Entity<Debugger>, cx: &mut Context<Self>) -> Self {
        Self {
            zoom: 1.,
            offset: Point::default(),
            dragging: None,
            focus_handle: cx.focus_handle(),
            _subscription: cx.observe(&debugger, |_, _, cx| cx.notify()),
            debugger,
        }
    }

    fn groups(&self, cx: &App) -> Vec<Group<ThreadKey>> {
        let sessions = self.debugger.read(cx).sessions().iter();
        let stacks = sessions.flat_map(|session| {
            session.threads().iter().map(|thread| {
                let calls = thread.frames.iter().map(|frame| Call {
                    name: frame.name.clone(),
                    is_external: frame.source.is_none(),
                });
                ((session.id, thread.id), calls.collect::<Vec<_>>())
            })
        });
        merge(&stacks.collect::<Vec<_>>())
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(*ZOOMS.start(), *ZOOMS.end());
        cx.notify();
    }

    fn on_wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(20.));
        if event.modifiers.control {
            let factor = if delta.y > px(0.) { 1.1 } else { 1. / 1.1 };
            self.set_zoom(self.zoom * factor, cx);
        } else {
            self.offset += delta;
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn on_drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.dragging else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.dragging = None;
            return;
        }
        self.offset += event.position - from;
        self.dragging = Some(event.position);
        cx.notify();
    }

    fn render_group(
        &self,
        index: usize,
        group: &Group<ThreadKey>,
        current: Option<(ThreadKey, usize)>,
        scale: f32,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let count = group.threads.len();
        let title = if count == 1 { "1 thread".to_owned() } else { format!("{count} threads") };
        let debugger = self.debugger.read(cx);
        let names: Vec<_> =
            group.threads.iter().map(|thread| debugger.thread_label(*thread).to_string()).collect();
        let names = SharedString::from(names.join("\n"));
        let has_current = current.is_some_and(|(thread, _)| group.threads.contains(&thread));
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let border = if has_current { accents(cx).current_line } else { theme.border };
        let arrow = accents(cx).current_line;
        let row = px(ROW * scale);
        let calls = group.calls.iter().enumerate().map(|(position, call)| {
            let is_here = current.is_some_and(|current| call.at.contains(&current));
            // The current thread stays, when it is one of these.
            let target = call
                .at
                .iter()
                .find(|(thread, _)| current.is_some_and(|(now, _)| now == *thread))
                .or(call.at.first())
                .copied();
            h_flex()
                .id(position)
                .aria_label(format!("{}, {title}", call.name))
                .h(row)
                .flex_none()
                .hover(move |row| row.bg(hover))
                .when(call.is_external, |row| row.text_color(muted))
                .child(div().w(px(ARROW * scale)).flex_none().when(is_here, |slot| {
                    let icon = Icon::new(AppIcon::CurrentLine).size(px(TEXT * scale));
                    slot.pl(px(3. * scale)).child(icon.text_color(arrow))
                }))
                .child(div().truncate().child(SharedString::from(call.name.clone())))
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    if let Some((thread, frame)) = target.filter(|_| event.click_count() == 2) {
                        this.debugger.update(cx, |debugger, cx| {
                            debugger.choose_thread(thread, Some(frame), cx);
                        });
                    }
                }))
                .test_support()
        });
        v_flex()
            .id(("group", index))
            .rounded(px(4. * scale))
            .border_1()
            .border_color(border)
            .bg(editor_background(cx))
            .overflow_hidden()
            .shadow_sm()
            .child(
                h_flex()
                    .h(row)
                    .flex_none()
                    .justify_center()
                    .font_semibold()
                    .bg(theme.muted)
                    .child(title.clone()),
            )
            .children(calls.collect::<Vec<_>>())
            .tooltip(move |window, cx| Tooltip::new(names.clone()).build(window, cx))
    }
}

/// Room for the names, in a font where all letters have the same width.
fn size(group: &Group<ThreadKey>, letter: f32) -> (f32, f32) {
    let longest = group.calls.iter().map(|call| call.name.chars().count()).max();
    let width = longest.unwrap_or_default().max(12) as f32 * letter + ARROW + 12.;
    (width, (group.calls.len() + 1) as f32 * ROW + 2.)
}

impl BasePanel for ParallelStacksPanel {
    fn panel_name(&self) -> &'static str {
        "parallel-stacks"
    }
}

impl Panel for ParallelStacksPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some("Pilhas Paralelas".into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Pilhas Paralelas"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for ParallelStacksPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ParallelStacksPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Only while the tab shows: it is one request for each thread.
        let debugger = self.debugger.clone();
        cx.defer(move |cx| debugger.update(cx, |debugger, cx| debugger.load_all_stacks(cx)));
        let groups = self.groups(cx);
        let scale = f32::from(ui_px(1., cx)) * self.zoom;
        let mono = cx.theme().mono_font_family.clone();
        let font = window.text_system().resolve_font(&gpui_kit::font(mono.clone()));
        let letter = window
            .text_system()
            .advance(font, px(TEXT), 'm')
            .map_or(TEXT * 0.6, |advance| f32::from(advance.width));
        let sizes: Vec<_> = groups.iter().map(|group| size(group, letter)).collect();
        let areas = layout(&groups, &sizes, GAP);
        let place = |element: gpui_kit::Stateful<gpui_kit::Div>, area: &Area| {
            element
                .absolute()
                .left(self.offset.x + px((area.x + MARGIN) * scale))
                .top(self.offset.y + px((area.y + MARGIN) * scale))
                .w(px(area.width * scale))
                .h(px(area.height * scale))
        };
        let debugger = self.debugger.read(cx);
        let frame = debugger.stopped().map(|stopped| stopped.frame);
        let current = debugger.current_thread().zip(frame);
        let empty = groups.is_empty().then_some(match debugger.is_active() {
            true if debugger.stopped().is_some() => "Lendo as pilhas...",
            true => "O programa está em execução.",
            false => "Inicie a depuração para ver as pilhas.",
        });
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let lines: Vec<_> = links(&groups, &areas, GAP, 1.5)
            .iter()
            .enumerate()
            .map(|(index, area)| place(div().id(("link", index)).bg(muted.opacity(0.6)), area))
            .collect();
        let boxes: Vec<_> = groups
            .iter()
            .zip(&areas)
            .enumerate()
            .map(|(index, (group, area))| {
                place(self.render_group(index, group, current, scale, cx), area)
            })
            .collect();
        let zoom = SharedString::from(format!("{:.0}%", self.zoom * 100.));
        let button = |id: &'static str, label: SharedString, hint: &'static str| {
            Button::new(id).ghost().xsmall().label(label).tooltip(hint).accessibility_label(hint)
        };
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(
                h_flex()
                    .flex_none()
                    .px_3()
                    .py_1()
                    .gap_1()
                    .border_b_1()
                    .border_color(border)
                    .text_sm()
                    .text_color(muted)
                    .child("Threads que passaram pelas mesmas chamadas dividem uma caixa.")
                    .child(div().flex_1())
                    .child(button("zoom-out", "−".into(), "Diminuir").on_click(
                        cx.listener(|this, _, _, cx| this.set_zoom(this.zoom / 1.25, cx)),
                    ))
                    .child(
                        button("zoom-reset", zoom, "Voltar ao tamanho e ao lugar do começo")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.offset = Point::default();
                                this.set_zoom(1., cx);
                            })),
                    )
                    .child(button("zoom-in", "+".into(), "Aumentar").on_click(
                        cx.listener(|this, _, _, cx| this.set_zoom(this.zoom * 1.25, cx)),
                    )),
            )
            .children(empty.map(|text| div().px_3().py_2().text_color(muted).child(text)))
            .child(
                div()
                    .id("stacks")
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .font_family(mono)
                    .text_size(px(TEXT * scale))
                    .cursor_grab()
                    .on_scroll(cx.listener(Self::on_wheel))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, _| {
                            this.dragging = Some(point(event.position.x, event.position.y));
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.dragging = None),
                    )
                    .on_mouse_move(cx.listener(Self::on_drag))
                    .children(lines)
                    .children(boxes),
            )
    }
}
