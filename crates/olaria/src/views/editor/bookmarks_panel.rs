//! The Bookmarks window (OLARIA-037), as Visual Studio's: a toolbar, folders and the bookmarks
//! with their checkbox, name, file and line. Names are edited in place, without a dialog.

use std::path::PathBuf;

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::editing::bookmarks::{Bookmark, Bookmarks};

use crate::{
    assets::AppIcon,
    integrations::bookmarks::BookmarkStore,
    theme::{accents, editor_background, editor_colors, ui},
};

/// Requests of the window that the workspace carries out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookmarksEvent {
    /// Show this line of this file.
    Open(PathBuf, u32),
    /// "Anterior"/"Próximo", with `true` for the ones that stay in the folder.
    Step { next: bool, in_folder: bool },
}

/// What a row of the list is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selected {
    Folder(String),
    Bookmark(u64),
}

/// A bookmark being dragged onto a folder.
#[derive(Clone)]
struct DraggedBookmark {
    id: u64,
    name: SharedString,
}

impl Render for DraggedBookmark {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_1()
            .px_2()
            .py_1()
            .rounded(px(4.))
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                Icon::new(AppIcon::BookmarkFilled)
                    .small()
                    .text_color(editor_colors(cx).overview.bookmark),
            )
            .child(self.name.clone())
    }
}

struct Renaming {
    target: Selected,
    input: Entity<InputState>,
    _subscription: Subscription,
}

pub struct BookmarksPanel {
    store: Entity<BookmarkStore>,
    root: PathBuf,
    selected: Option<Selected>,
    renaming: Option<Renaming>,
    focus_handle: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<BookmarksEvent> for BookmarksPanel {}
impl EventEmitter<PanelEvent> for BookmarksPanel {}

enum Row<'a> {
    Folder(&'a str),
    Bookmark(&'a Bookmark, bool),
}

/// The rows in order: bookmarks outside folders, then each folder with its bookmarks.
fn rows(bookmarks: &Bookmarks) -> Vec<Row<'_>> {
    let ordered = bookmarks.ordered();
    let mut rows: Vec<_> =
        ordered.iter().filter(|b| b.folder.is_none()).map(|b| Row::Bookmark(b, false)).collect();
    for folder in &bookmarks.folders {
        rows.push(Row::Folder(folder));
        let inside = ordered.iter().filter(|b| b.folder.as_deref() == Some(folder.as_str()));
        rows.extend(inside.map(|b| Row::Bookmark(b, true)));
    }
    rows
}

impl BookmarksPanel {
    pub fn new(store: Entity<BookmarkStore>, root: PathBuf, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&store, |_, _, cx| cx.notify());
        Self {
            store,
            root,
            selected: None,
            renaming: None,
            focus_handle: cx.focus_handle(),
            _subscription: subscription,
        }
    }

    pub fn selected(&self) -> Option<&Selected> {
        self.selected.as_ref()
    }

    /// Whether a name is being typed, and in which row, for the tests.
    pub fn renaming(&self) -> Option<&Selected> {
        self.renaming.as_ref().map(|renaming| &renaming.target)
    }

    pub fn select(&mut self, selected: Option<Selected>, cx: &mut Context<Self>) {
        self.selected = selected;
        cx.notify();
    }

    /// "Nova pasta": the folder appears with its name ready to be typed.
    pub fn new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.store.update(cx, |store, cx| store.change(cx, Bookmarks::add_folder));
        self.selected = Some(Selected::Folder(name.clone()));
        self.begin_rename(Selected::Folder(name), window, cx);
    }

    /// F2 or a slow second click: edits the name in place. Enter or leaving keeps it; Esc does not.
    pub fn begin_rename(&mut self, target: Selected, window: &mut Window, cx: &mut Context<Self>) {
        let bookmarks = self.store.read(cx).bookmarks();
        let initial = match &target {
            Selected::Folder(name) => name.clone(),
            Selected::Bookmark(id) => match bookmarks.get(*id) {
                Some(bookmark) => bookmark.name.clone(),
                None => return,
            },
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.finish_rename(true, window, cx)
                }
                _ => {}
            });
        input.update(cx, |input, cx| {
            input.select_all(window, cx);
            input.focus(window, cx);
        });
        self.renaming = Some(Renaming { target, input, _subscription: subscription });
        cx.notify();
    }

    fn finish_rename(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else { return };
        let name = renaming.input.read(cx).value().to_string();
        if keep {
            self.store.update(cx, |store, cx| match &renaming.target {
                Selected::Bookmark(id) => store.change(cx, |b| b.rename(*id, &name)),
                Selected::Folder(old) => {
                    if store.change(cx, |b| b.rename_folder(old, &name)) {
                        self.selected = Some(Selected::Folder(name.trim().to_owned()));
                    }
                }
            });
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// "Excluir": the selected bookmark, or the folder with its bookmarks.
    pub fn delete_selected(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.selected.take() else { return };
        self.store.update(cx, |store, cx| match selected {
            Selected::Bookmark(id) => store.change(cx, |b| b.remove(id)),
            Selected::Folder(name) => store.change(cx, |b| b.remove_folder(&name)),
        });
    }

    pub fn open_selected(&mut self, cx: &mut Context<Self>) {
        let Some(Selected::Bookmark(id)) = &self.selected else { return };
        if let Some(bookmark) = self.store.read(cx).bookmarks().get(*id) {
            cx.emit(BookmarksEvent::Open(bookmark.path.clone(), bookmark.line));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.is_some() {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                self.finish_rename(false, window, cx);
            }
            return;
        }
        match event.keystroke.key.as_str() {
            "f2" => {
                if let Some(selected) = self.selected.clone() {
                    self.begin_rename(selected, window, cx);
                }
            }
            "delete" => self.delete_selected(cx),
            "enter" => self.open_selected(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = accents(cx);
        let empty = self.store.read(cx).bookmarks().is_empty();
        let tool = |id: &'static str, icon: AppIcon, label: &'static str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(label)
                .accessibility_label(label)
        };
        let step = |next, in_folder| {
            cx.listener(move |_, _, _, cx: &mut Context<Self>| {
                cx.emit(BookmarksEvent::Step { next, in_folder });
            })
        };
        h_flex()
            .flex_none()
            .px_2()
            .py_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                tool("bookmark-new-folder", AppIcon::FolderAdd, "Nova pasta")
                    .text_color(colors.amber)
                    .on_click(cx.listener(|this, _, window, cx| this.new_folder(window, cx))),
            )
            .child(
                tool("bookmark-previous", AppIcon::ArrowPrevious, "Indicador anterior")
                    .disabled(empty)
                    .on_click(step(false, false)),
            )
            .child(
                tool("bookmark-next", AppIcon::ArrowNext, "Próximo indicador")
                    .disabled(empty)
                    .on_click(step(true, false)),
            )
            .child(
                tool("bookmark-previous-folder", AppIcon::ArrowLeft, "Indicador anterior na pasta")
                    .disabled(empty)
                    .on_click(step(false, true)),
            )
            .child(
                tool("bookmark-next-folder", AppIcon::ArrowRight, "Próximo indicador na pasta")
                    .disabled(empty)
                    .on_click(step(true, true)),
            )
            .child(
                tool("bookmark-toggle-all", AppIcon::ToggleAll, "Alternar todos os indicadores")
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |store, cx| {
                            store.change(cx, Bookmarks::toggle_all_enabled)
                        });
                    })),
            )
            .child(
                tool("bookmark-delete", AppIcon::Delete, "Excluir")
                    .text_color(cx.theme().danger)
                    .disabled(self.selected.is_none())
                    .on_click(cx.listener(|this, _, _, cx| this.delete_selected(cx))),
            )
    }

    fn name_or_field(&self, target: &Selected, name: &str) -> gpui_kit::AnyElement {
        match &self.renaming {
            Some(renaming) if renaming.target == *target => {
                Input::new(&renaming.input).xsmall().w(ui(200.)).into_any_element()
            }
            _ => div().truncate().child(name.to_owned()).into_any_element(),
        }
    }

    fn render_folder(
        &self,
        index: usize,
        name: &str,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let target = Selected::Folder(name.to_owned());
        let selected = self.selected.as_ref() == Some(&target);
        let folder = name.to_owned();
        let click_target = target.clone();
        h_flex()
            .id(("bookmark-folder", index))
            .h(ui(24.))
            .px_2()
            .gap_2()
            .when(selected, |row| row.bg(cx.theme().list_active))
            .aria_label(format!("Pasta {name}"))
            .child(Icon::new(AppIcon::Folder).small().text_color(accents(cx).amber))
            .child(self.name_or_field(&target, name))
            .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                let again = this.selected.as_ref() == Some(&click_target);
                this.select(Some(click_target.clone()), cx);
                this.focus_handle.focus(window, cx);
                if again && event.click_count() == 1 {
                    this.begin_rename(click_target.clone(), window, cx);
                }
            }))
            .drag_over::<DraggedBookmark>(|row, _, _, cx| row.bg(cx.theme().drop_target))
            .on_drop(cx.listener(move |this, dragged: &DraggedBookmark, _, cx| {
                // The list around also takes drops, to take bookmarks out of folders.
                cx.stop_propagation();
                this.store.update(cx, |store, cx| {
                    store.change(cx, |b| b.move_to_folder(dragged.id, Some(&folder)));
                });
            }))
            .test_support()
            .into_any_element()
    }

    fn render_bookmark(
        &self,
        index: usize,
        bookmark: &Bookmark,
        nested: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let target = Selected::Bookmark(bookmark.id);
        let selected = self.selected.as_ref() == Some(&target);
        let id = bookmark.id;
        let file = bookmark.path.strip_prefix(&self.root).unwrap_or(&bookmark.path);
        let (path, line) = (bookmark.path.clone(), bookmark.line);
        let dragged = DraggedBookmark { id, name: bookmark.name.clone().into() };
        let click_target = target.clone();
        let color = match bookmark.enabled {
            true => editor_colors(cx).overview.bookmark,
            false => cx.theme().muted_foreground,
        };
        h_flex()
            .id(("bookmark", index))
            .h(ui(24.))
            .px_2()
            .gap_2()
            .when(nested, |row| row.pl(ui(28.)))
            .when(selected, |row| row.bg(cx.theme().list_active))
            .aria_label(format!("{} {} linha {}", bookmark.name, file.display(), line + 1))
            .child(
                Checkbox::new(("bookmark-enabled", index))
                    .checked(bookmark.enabled)
                    .accessibility_label(format!("Habilitar {}", bookmark.name))
                    .on_click(cx.listener(move |this, enabled: &bool, _, cx| {
                        let enabled = *enabled;
                        this.store.update(cx, |store, cx| {
                            store.change(cx, |b| b.set_enabled(id, enabled))
                        });
                    })),
            )
            .child(Icon::new(AppIcon::BookmarkFilled).small().text_color(color))
            .child(div().w(ui(200.)).flex_none().child(self.name_or_field(&target, &bookmark.name)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(file.display().to_string()),
            )
            .child(div().flex_none().w(ui(56.)).text_right().child((line + 1).to_string()))
            .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    cx.emit(BookmarksEvent::Open(path.clone(), line));
                    return;
                }
                let again = this.selected.as_ref() == Some(&click_target);
                this.select(Some(click_target.clone()), cx);
                this.focus_handle.focus(window, cx);
                if again {
                    this.begin_rename(click_target.clone(), window, cx);
                }
            }))
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .test_support()
            .into_any_element()
    }
}

impl BasePanel for BookmarksPanel {
    fn panel_name(&self) -> &'static str {
        "bookmarks"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for BookmarksPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Indicadores"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for BookmarksPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BookmarksPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bookmarks = self.store.read(cx).bookmarks().clone();
        let rows: Vec<_> = rows(&bookmarks)
            .into_iter()
            .enumerate()
            .map(|(index, row)| match row {
                Row::Folder(name) => self.render_folder(index, name, cx),
                Row::Bookmark(bookmark, nested) => {
                    self.render_bookmark(index, bookmark, nested, cx)
                }
            })
            .collect();
        let empty = rows.is_empty();
        v_flex()
            .id("bookmarks-panel")
            .key_context("Bookmarks")
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key))
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .flex_none()
                    .h(ui(22.))
                    .px_2()
                    .gap_2()
                    .text_color(cx.theme().muted_foreground)
                    .border_b_1()
                    .border_color(cx.theme().border.opacity(0.5))
                    .child(div().w(ui(42.)).flex_none())
                    .child(div().w(ui(200.)).flex_none().child("Indicador"))
                    .child(div().flex_1().child("Arquivo"))
                    .child(div().w(ui(56.)).flex_none().text_right().child("Linha")),
            )
            .map(|panel| match empty {
                true => panel.child(
                    div()
                        .p_3()
                        .text_color(cx.theme().muted_foreground)
                        .child("Nenhum indicador. Use Ctrl+K, Ctrl+K numa linha do código."),
                ),
                false => panel.child(
                    v_flex()
                        .id("bookmark-rows")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .children(rows)
                        // Dropping outside the folders takes the bookmark out of them.
                        .on_drop(cx.listener(|this, dragged: &DraggedBookmark, _, cx| {
                            this.store.update(cx, |store, cx| {
                                store.change(cx, |b| b.move_to_folder(dragged.id, None));
                            });
                        })),
                ),
            })
    }
}
