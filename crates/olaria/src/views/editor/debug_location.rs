//! "Local de Depuração" (OLARIA-052): which program and which call are in the panels and in the
//! code.

use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder as _,
};

use super::EditorView;
use crate::{
    actions::{DEBUG_LOCATION, StopProcess},
    assets::AppIcon,
    integrations::debugger::{Frame, Session},
    theme::ui,
};

/// How many calls the list shows: the whole stack is in "Pilha de chamadas".
const SHOWN_FRAMES: usize = 40;

fn process_label(session: &Session) -> SharedString {
    match session.process {
        Some(process) => format!("[{process}] {}", session.name).into(),
        None => session.name.clone(),
    }
}

fn frame_label(frame: &Frame) -> SharedString {
    frame.name.clone().into()
}

impl EditorView {
    /// The bar, while something is being debugged.
    pub(super) fn render_debug_location(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let debugger = self.debugger.read(cx);
        let current = debugger.session()?;
        let sessions: Vec<_> = debugger
            .sessions()
            .iter()
            .map(|session| {
                let state = if session.is_stopped() { "Parado" } else { "Em execução" };
                let label = SharedString::from(format!("{} ({state})", process_label(session)));
                (session.id, label, session.id == current.id)
            })
            .collect();
        let has_several = sessions.len() > 1;
        let process = process_label(current);
        let stopped = debugger.stopped();
        let shows_external = debugger.options().show_external_code;
        let frames: Vec<_> = stopped
            .iter()
            .flat_map(|stopped| {
                let frames = stopped.frames.iter().enumerate();
                let shown = frames.filter(|(index, frame)| {
                    shows_external || frame.source.is_some() || *index == stopped.frame
                });
                shown.take(SHOWN_FRAMES)
            })
            .map(|(index, frame)| (index, frame_label(frame), frame.source.is_some()))
            .collect();
        let frame = stopped
            .and_then(|stopped| Some(frame_label(stopped.frames.get(stopped.frame)?)))
            .unwrap_or_default();
        let current_frame = stopped.map(|stopped| stopped.frame);
        let thread = debugger.current_thread().map(|key| debugger.thread_label(key));
        let threads: Vec<_> = current
            .threads()
            .iter()
            .map(|thread| (current.id, thread.id))
            .map(|key| (key, debugger.thread_label(key), Some(key) == debugger.current_thread()))
            .collect();
        let of_thread = self.debugger.clone();
        let muted = cx.theme().muted_foreground;
        let list = |id: &'static str, name: &'static str, label: SharedString| {
            Button::new(id)
                .xsmall()
                .outline()
                .label(label)
                .accessibility_label(name)
                .tooltip(name)
                .dropdown_caret(true)
        };
        let title = |text: &'static str| div().text_color(muted).child(text);
        let of_process = self.debugger.clone();
        let of_frame = self.debugger.clone();
        Some(
            h_flex()
                .id("debug-location")
                .key_context(DEBUG_LOCATION)
                .flex_none()
                .px_3()
                .pb_1()
                .gap_2()
                .text_sm()
                .child(title("Processo:"))
                .child(list("location-process", "Processo", process).dropdown_menu(
                    move |menu, _, _| {
                        sessions.iter().fold(menu, |menu, (id, label, is_current)| {
                            let (debugger, id) = (of_process.clone(), *id);
                            menu.item(
                                PopupMenuItem::new(label.clone()).checked(*is_current).on_click(
                                    move |_, _, cx| {
                                        debugger.update(cx, |debugger, cx| {
                                            debugger.choose_session(id, cx);
                                        });
                                    },
                                ),
                            )
                        })
                    },
                ))
                .when(has_several, |bar| {
                    bar.child(
                        Button::new("stop-process")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(AppIcon::Stop).text_color(cx.theme().danger))
                            .tooltip("Encerrar só este processo (Shift+F5 com o foco nesta barra)")
                            .accessibility_label("Encerrar só este processo")
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(StopProcess), cx);
                            }),
                    )
                })
                .when_some(thread.filter(|_| !threads.is_empty()), |bar, thread| {
                    bar.child(title("Thread:")).child(
                        list("location-thread", "Thread", thread).dropdown_menu(
                            move |menu, _, _| {
                                threads.iter().fold(menu, |menu, (key, label, is_current)| {
                                    let (debugger, key) = (of_thread.clone(), *key);
                                    let item = PopupMenuItem::new(label.clone());
                                    menu.item(item.checked(*is_current).on_click(
                                        move |_, _, cx| {
                                            debugger.update(cx, |debugger, cx| {
                                                debugger.choose_thread(key, None, cx);
                                            });
                                        },
                                    ))
                                })
                            },
                        ),
                    )
                })
                .when(!frame.is_empty(), |bar| {
                    bar.child(title("Quadro de pilha:")).child(
                        list("location-frame", "Quadro de pilha", frame)
                            .max_w(ui(420.))
                            .dropdown_menu(move |menu, _, _| {
                                let frames = frames.iter();
                                frames.fold(menu, |menu, (index, label, has_source)| {
                                    let (debugger, index) = (of_frame.clone(), *index);
                                    menu.item(
                                        PopupMenuItem::new(label.clone())
                                            .checked(Some(index) == current_frame)
                                            .disabled(!has_source)
                                            .on_click(move |_, _, cx| {
                                                debugger.update(cx, |debugger, cx| {
                                                    debugger.select_frame(index, cx);
                                                });
                                            }),
                                    )
                                })
                            }),
                    )
                }),
        )
    }
}
