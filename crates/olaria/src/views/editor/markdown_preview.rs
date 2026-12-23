//! Preview of a Markdown file, in a group to the right of the editor (OLARIA-039). It follows
//! the text as it is typed and the cursor as it moves.

use std::time::Duration;

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Task, WeakEntity, Window,
    component::{
        Placement,
        dock::{BasePanel, DockPlacement, Panel, PanelControl, PanelEvent, PanelId, panel_handle},
        input::InputEvent,
        text::{TextView, TextViewState},
        v_flex,
    },
    div,
};
use olaria_core::language::data::markdown;

use super::{DocumentPanel, EditorView};
use crate::theme::editor_background;

/// Waits this long after a key before drawing the preview again.
const UPDATE_DELAY: Duration = Duration::from_millis(150);

pub struct MarkdownPreview {
    source: WeakEntity<DocumentPanel>,
    name: SharedString,
    state: Entity<TextViewState>,
    /// The block shown, to scroll only when the cursor goes to another one.
    block: Option<usize>,
    updating: Option<Task<()>>,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<PanelEvent> for MarkdownPreview {}

impl MarkdownPreview {
    pub fn new(source: &Entity<DocumentPanel>, cx: &mut Context<Self>) -> Self {
        let text = source.read(cx).text(cx).to_string();
        let name =
            source.read(cx).document().path().file_name().unwrap_or_default().to_string_lossy();
        let name = SharedString::from(name.into_owned());
        let state =
            cx.new(|cx| TextViewState::markdown(&text, cx).scrollable(true).selectable(true));
        let editor = source.read(cx).editor().clone();
        let subscriptions = [
            cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.schedule_update(cx);
                }
            }),
            cx.observe(&editor, |this, _, cx| this.follow_cursor(cx)),
        ];
        Self {
            source: source.downgrade(),
            name,
            state,
            block: None,
            updating: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn source(&self) -> &WeakEntity<DocumentPanel> {
        &self.source
    }

    /// The text the preview shows, for tests.
    pub fn text(&self, cx: &App) -> String {
        self.state.read(cx).rendered_text().as_str().to_owned()
    }

    fn schedule_update(&mut self, cx: &mut Context<Self>) {
        let timer = cx.background_executor().timer(UPDATE_DELAY);
        self.updating = Some(cx.spawn(async move |this, cx| {
            timer.await;
            this.update(cx, |this, cx| {
                let Some(source) = this.source.upgrade() else { return };
                let text = source.read(cx).text(cx).to_string();
                this.state.update(cx, |state, cx| state.set_text(&text, cx));
                this.block = None;
                this.follow_cursor(cx);
            })
            .ok();
        }));
    }

    /// Scrolls the preview to the block of the editor's cursor.
    fn follow_cursor(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.source.upgrade() else { return };
        let editor = source.read(cx).editor().read(cx);
        let text = editor.text().to_string();
        let line = editor.cursor_position().line as usize;
        let blocks = markdown::block_lines(&text);
        let Some(&start) = blocks.get(markdown::block_at(&blocks, line)) else { return };
        let block = markdown::block_at(&blocks, line);
        if self.block == Some(block) {
            return;
        }
        self.block = Some(block);
        let offset = olaria_core::language::data::offset_of(&text, start, 0);
        let end = text[offset..]
            .find('\n')
            .map_or(text.len(), |end| offset + end)
            .max(offset + 1)
            .min(text.len());
        self.state.update(cx, |state, cx| {
            if let Some(range) = state.rendered_text().range_for_source(offset..end) {
                state.reveal_range(range.start..range.start, cx).ok();
            }
        });
    }
}

impl BasePanel for MarkdownPreview {
    fn panel_name(&self) -> &'static str {
        "markdown-preview"
    }
}

impl Panel for MarkdownPreview {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(format!("Prévia: {}", self.name).into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        format!("Prévia: {}", self.name)
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for MarkdownPreview {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for MarkdownPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("markdown-preview")
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(div().size_full().px_4().py_3().child(TextView::new(&self.state).size_full()))
    }
}

impl EditorView {
    /// "Prévia lado a lado": the preview of the Markdown document in a group to its right.
    pub fn show_markdown_preview(
        &mut self,
        document: &Entity<DocumentPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.previews.retain(|preview| preview.upgrade().is_some());
        let open = self
            .previews
            .iter()
            .filter_map(WeakEntity::upgrade)
            .find(|preview| preview.read(cx).source().entity_id() == document.entity_id());
        if let Some(preview) = open {
            let id = PanelId::from(preview.entity_id());
            self.dock.update(cx, |dock, cx| dock.select_panel(id, window, cx));
            return;
        }
        let preview = cx.new(|cx| MarkdownPreview::new(document, cx));
        self.previews.push(preview.downgrade());
        let id = PanelId::from(preview.entity_id());
        let group = self.group_of(PanelId::from(document.entity_id()), cx);
        self.dock.update(cx, |dock, cx| {
            dock.add_panel_view(
                panel_handle(preview.clone()),
                DockPlacement::Center,
                None,
                window,
                cx,
            );
        });
        if let Some(group) = group {
            self.move_tab(id, group, None, window, cx);
            self.dock.update(cx, |dock, cx| dock.split_at(group, id, Placement::Right, window, cx));
        }
        // The editor keeps the focus, to go on typing.
        self.activate(document, window, cx);
    }

    /// The preview of `document`, if it is open.
    pub fn markdown_preview(
        &self,
        document: &Entity<DocumentPanel>,
        cx: &App,
    ) -> Option<Entity<MarkdownPreview>> {
        self.previews
            .iter()
            .filter_map(WeakEntity::upgrade)
            .find(|preview| preview.read(cx).source().entity_id() == document.entity_id())
    }
}
