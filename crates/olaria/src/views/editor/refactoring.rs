//! In the code (OLARIA-043): which refactorings the server offers for the selection, and the field
//! that renames a symbol where it is.

use std::{ops::Range, rc::Rc, time::Duration};

use anyhow::Result;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, TestSupportExt as _, Window, anchored,
    component::{
        ActiveTheme as _, Sizable as _,
        input::{Input, InputEvent, InputState, Rope},
        v_flex,
    },
    deferred, div, point, px,
};
use olaria_core::language::{edit_plan::Operation, refactoring::Refactoring};

use super::{DocumentEvent, DocumentPanel, visuals::word_around};
use crate::{integrations::language::OpenTexts, theme::ui};

/// Waits for the cursor to stop before asking.
const OFFER_DELAY: Duration = Duration::from_millis(400);

/// Something to change in many places, asked from inside the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefactorRequest {
    Run(Refactoring),
    /// An action the user chose, already answered: its title, what it changes and the texts it is
    /// about.
    Apply(SharedString, Vec<Operation>, OpenTexts),
    /// The symbol at the cursor gets this name, after a preview or right away.
    Rename {
        name: String,
        preview: bool,
    },
}

/// Who knows the refactorings, like Roslyn for C#.
pub trait RefactoringSource {
    /// `None` when it cannot answer now.
    fn refactorings(
        &self,
        text: &Rope,
        selection: Range<usize>,
        cx: &mut App,
    ) -> Option<Task<Result<Vec<Refactoring>>>>;
}

struct RenameField {
    input: Entity<InputState>,
    /// Where the symbol starts.
    at: usize,
    old: String,
    _subscription: Subscription,
}

pub struct RefactoringState {
    source: Option<Rc<dyn RefactoringSource>>,
    selection: Range<usize>,
    /// `None` until the server answers about the selection.
    offered: Option<Vec<Refactoring>>,
    lookup: Task<()>,
    rename: Option<RenameField>,
}

impl Default for RefactoringState {
    fn default() -> Self {
        Self { source: None, selection: 0..0, offered: None, lookup: Task::ready(()), rename: None }
    }
}

impl DocumentPanel {
    pub fn set_refactoring_source(&mut self, source: Option<Rc<dyn RefactoringSource>>) {
        self.refactoring.source = source;
    }

    /// Those worth trying at the selection: what the server offers, or all of them while it has
    /// not answered.
    pub fn refactorings(&self) -> Vec<Refactoring> {
        match (&self.refactoring.source, &self.refactoring.offered) {
            (None, _) => Vec::new(),
            (Some(_), Some(offered)) => offered.clone(),
            (Some(_), None) => Refactoring::ALL.to_vec(),
        }
    }

    /// Whether the server already answered about the selection.
    pub(super) fn offered_refactorings(&self) -> &[Refactoring] {
        self.refactoring.offered.as_deref().unwrap_or_default()
    }

    /// The selection or the text changed.
    pub(super) fn refactorings_after_change(&mut self, edited: bool, cx: &mut Context<Self>) {
        let Some(source) = self.refactoring.source.clone() else { return };
        let selection = self.editor().read(cx).selected_range();
        if !edited && selection == self.refactoring.selection {
            return;
        }
        self.refactoring.selection = selection.clone();
        self.refactoring.offered = None;
        self.refactoring.lookup = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(OFFER_DELAY).await;
            let asked = this.update(cx, |this, cx| {
                let text = this.editor().read(cx).text().clone();
                source.refactorings(&text, selection, cx)
            });
            let Some(task) = asked.ok().flatten() else { return };
            if let Ok(offered) = task.await {
                this.update(cx, |this, _| this.refactoring.offered = Some(offered)).ok();
            }
        });
    }

    /// Moves the cursor to a name that was just made up and opens the field over it.
    pub fn start_rename_at(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.editor().clone().update(cx, |editor, cx| editor.set_selected_range(at..at, cx));
        self.start_rename(window, cx);
    }

    /// Opens the field over the symbol at the cursor.
    pub fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor().read(cx);
        let Some(word) = word_around(editor.text(), editor.cursor()) else { return };
        let old = editor.text().slice(word.clone()).to_string();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(old.clone()));
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { shift, .. } => this.finish_rename(*shift, window, cx),
                InputEvent::Blur => this.cancel_rename(cx),
                _ => {}
            });
        input.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
        self.refactoring.rename =
            Some(RenameField { input, at: word.start, old, _subscription: subscription });
        cx.notify();
    }

    /// The name being typed over a symbol.
    pub fn renaming(&self, cx: &App) -> Option<SharedString> {
        self.refactoring.rename.as_ref().map(|field| field.input.read(cx).value())
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.refactoring.rename.take().is_some() {
            cx.notify();
        }
    }

    fn finish_rename(&mut self, preview: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.refactoring.rename.take() else { return };
        self.editor().clone().update(cx, |editor, cx| editor.focus(window, cx));
        let name = field.input.read(cx).value().trim().to_owned();
        if !name.is_empty() && name != field.old {
            cx.emit(DocumentEvent::Refactor(RefactorRequest::Rename { name, preview }));
        }
        cx.notify();
    }

    pub(super) fn render_rename(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let field = self.refactoring.rename.as_ref()?;
        let editor = self.editor().read(cx);
        let at = field.at.min(editor.text().len());
        let line = editor.range_to_bounds(&(at..at))?;
        let popup = v_flex()
            .id("rename-field")
            .aria_label(format!("Renomear {}", field.old))
            .test_support()
            .occlude()
            .w(ui(300.))
            .p_2()
            .gap_1()
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .shadow_md()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.editor().clone().update(cx, |editor, cx| editor.focus(window, cx));
                    this.cancel_rename(cx);
                }
            }))
            .child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(Input::new(&field.input).small()),
            )
            .child(
                div()
                    .text_size(ui(11.))
                    .text_color(cx.theme().muted_foreground)
                    .child("Enter renomeia · Shift+Enter visualiza · Esc cancela"),
            );
        let element = deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .position(point(line.left(), line.bottom() + px(4.)))
                .snap_to_window_with_margin(px(8.))
                .child(popup),
        )
        .with_priority(1);
        Some(element.into_any_element())
    }
}
