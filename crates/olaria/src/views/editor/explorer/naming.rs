//! A name typed right in the tree, as in Visual Studio: a new folder appears in place with a text
//! field, and renaming turns the node's label into one.

use std::ops::Range;

use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, Entity, Hsla, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestSupportExt as _, WeakEntity, Window, anchored,
    component::{
        ActiveTheme as _, Sizable as _,
        input::{Input, InputEvent, InputState},
    },
    deferred, div, px,
};
use olaria_core::files::{names::WINDOWS_WARNING, windows_warning};

use super::{ExplorerPanel, Target};
use crate::{dialogs::Validate, theme::ui};

/// Runs when the user confirms a valid name.
pub type OnName = Box<dyn FnOnce(String, &mut Window, &mut App)>;

/// What the field names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamePlace {
    /// A new node, shown as the first child of the node `id`.
    NewChild,
    /// The node itself, which keeps its place.
    Rename,
}

pub struct NameRequest {
    pub place: NamePlace,
    pub initial: String,
    /// Part of the name to select, in bytes. `None` selects it all.
    pub select: Option<Range<usize>>,
    pub validate: Validate,
    pub on_name: OnName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Finish {
    Enter,
    Blur,
    Escape,
}

pub(super) struct Naming {
    /// Node renamed, or parent of the new node.
    pub(super) id: SharedString,
    pub(super) place: NamePlace,
    pub(super) input: Entity<InputState>,
    error: Option<SharedString>,
    validate: Validate,
    on_name: Option<OnName>,
    _subscription: Subscription,
}

/// Identifier of the node that holds the new name, under its parent.
pub(super) fn pending_id(parent: &str) -> SharedString {
    format!("{parent}/+novo").into()
}

impl Naming {
    /// Identifier of the node the field is drawn on.
    fn shown_id(&self) -> SharedString {
        match self.place {
            NamePlace::NewChild => pending_id(&self.id),
            NamePlace::Rename => self.id.clone(),
        }
    }
}

impl ExplorerPanel {
    /// Opens the field on the node of `target`: the one selected, or the first that shows it.
    pub fn name_in_tree(
        &mut self,
        target: &Target,
        request: NameRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected =
            self.selected_id(cx).filter(|id| self.target_of(id).as_ref() == Some(target));
        let id = selected.or_else(|| {
            let mut ids: Vec<_> = self.nodes.keys().cloned().collect();
            ids.sort();
            ids.into_iter().find(|id| self.target_of(id).as_ref() == Some(target))
        });
        if let Some(id) = id {
            self.begin_naming(id, request, window, cx);
        }
    }

    /// Opens the field on the node `id`. Enter or leaving the field confirms; Esc gives up.
    fn begin_naming(
        &mut self,
        id: SharedString,
        request: NameRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let NameRequest { place, initial, select, validate, on_name } = request;
        let error = validate(&initial).map(SharedString::from);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        let subscription = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            match event {
                InputEvent::Change => {
                    let value = input.read(cx).value();
                    if let Some(naming) = &mut this.naming {
                        naming.error = (naming.validate)(&value).map(SharedString::from);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.finish_naming(Finish::Enter, window, cx),
                // Clicking elsewhere keeps a valid name, as in Visual Studio.
                InputEvent::Blur => this.finish_naming(Finish::Blur, window, cx),
                InputEvent::Focus => {}
            }
        });
        input.update(cx, |input, cx| {
            match select {
                Some(range) => input.set_selected_range(range, cx),
                None => input.select_all(window, cx),
            }
            input.focus(window, cx);
        });
        let parent = id.clone();
        self.naming = Some(Naming {
            id,
            place,
            input,
            error,
            validate,
            on_name: Some(on_name),
            _subscription: subscription,
        });
        if place == NamePlace::NewChild {
            self.expanded.insert(parent.clone());
            self.load(&parent, cx);
        }
        self.rebuild(cx);
    }

    /// Ends the field. A valid name is handed over, except with Esc.
    pub(super) fn finish_naming(
        &mut self,
        how: Finish,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(naming) = &self.naming else { return };
        let name = naming.input.read(cx).value().trim().to_owned();
        let valid = naming.error.is_none() && !name.is_empty();
        if how == Finish::Enter && !valid {
            // The field stays, with the message, until the name is fixed or given up.
            return;
        }
        let Some(mut naming) = self.naming.take() else { return };
        let on_name = naming.on_name.take();
        self.rebuild(cx);
        self.focus_handle.focus(window, cx);
        if how != Finish::Escape
            && valid
            && let Some(on_name) = on_name
        {
            on_name(name, window, cx);
        }
    }

    /// Esc in the field.
    fn on_naming_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            cx.stop_propagation();
            self.finish_naming(Finish::Escape, window, cx);
        }
    }

    /// Identifier of the node the field is on, while a name is typed.
    pub(super) fn naming_node(&self) -> Option<SharedString> {
        self.naming.as_ref().map(Naming::shown_id)
    }

    /// The field drawn in place of the label of the node `id`, if it is being named. It is built
    /// again for each drawing (the list may draw a row more than once), so it only keeps data.
    pub(super) fn naming_field(
        &self,
        id: &SharedString,
        cx: &mut Context<Self>,
    ) -> Option<NameField> {
        let naming = self.naming.as_ref()?;
        if *id != naming.shown_id() {
            return None;
        }
        let theme = cx.theme();
        // A name that works on Linux but not on Windows only warns: Enter still accepts it.
        let value = naming.input.read(cx).value();
        let warning =
            naming.error.is_none() && windows_warning(value.rsplit('/').next().unwrap_or(&value));
        let (border, note) = match (&naming.error, warning) {
            (Some(error), _) => (theme.danger, Some((error.clone(), theme.danger))),
            (None, true) => (theme.warning, Some((WINDOWS_WARNING.into(), theme.warning))),
            (None, false) => (theme.ring, None),
        };
        Some(NameField {
            input: naming.input.clone(),
            border,
            note,
            popover: theme.popover,
            explorer: cx.weak_entity(),
        })
    }
}

/// The name field of the tree: the input, its border and the note under it.
pub(super) struct NameField {
    input: Entity<InputState>,
    border: Hsla,
    note: Option<(SharedString, Hsla)>,
    popover: Hsla,
    explorer: WeakEntity<ExplorerPanel>,
}

impl NameField {
    pub(super) fn element(&self, cx: &App) -> AnyElement {
        let _ = cx;
        let explorer = self.explorer.clone();
        let note = self.note.clone().map(|(text, color)| {
            deferred(
                anchored().anchor(Anchor::TopLeft).snap_to_window_with_margin(px(4.)).child(
                    div()
                        .id("tree-name-note")
                        .aria_label(text.clone())
                        .test_support()
                        .mt(ui(24.))
                        .px_2()
                        .py_1()
                        .rounded(ui(4.))
                        .border_1()
                        .border_color(color)
                        .bg(self.popover)
                        .text_color(color)
                        .text_size(ui(12.))
                        .child(text),
                ),
            )
            .with_priority(1)
        });
        div()
            .flex_1()
            .min_w_0()
            .capture_key_down(move |event, window, cx| {
                explorer.update(cx, |this, cx| this.on_naming_key(event, window, cx)).ok();
            })
            .child(
                Input::new(&self.input)
                    .id("tree-name")
                    .aria_label("Nome")
                    .xsmall()
                    .border_color(self.border),
            )
            .children(note)
            .into_any_element()
    }
}
