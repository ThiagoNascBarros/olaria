//! How the user arranged the program: where the tool windows are and the sizes given to panes and
//! columns (OLARIA-095). Kept between runs, for every solution.

use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    App, AppContext as _, BorrowAppContext as _, Entity, Global, Pixels, Task, Window,
    component::resizable::{ResizablePanel, ResizableState, resizable_panel},
};
use olaria_core::config::window_layout::WindowLayout;

use crate::theme::ui_px;

/// Dragging a divider changes the size many times a second.
const SAVE_DELAY: Duration = Duration::from_millis(400);

struct Arrangement {
    layout: WindowLayout,
    file: PathBuf,
    saving: Option<Task<()>>,
}

impl Global for Arrangement {}

/// Reads what was saved. A file that cannot be read is the same as none: only sizes are lost.
pub fn install(file: PathBuf, cx: &mut App) {
    let layout = WindowLayout::load(&file).unwrap_or_default();
    let is_first = !cx.has_global::<Arrangement>();
    cx.set_global(Arrangement { layout, file, saving: None });
    if is_first {
        cx.on_app_quit(|cx| {
            let pending = cx.update_global(|this: &mut Arrangement, _| {
                this.saving.take().map(|_| (this.layout.clone(), this.file.clone()))
            });
            async move {
                if let Some((layout, file)) = pending {
                    layout.save(&file).ok();
                }
            }
        })
        .detach();
    }
}

/// The arrangement now; the first one of all if nothing was read.
pub fn layout(cx: &App) -> WindowLayout {
    cx.try_global::<Arrangement>().map(|this| this.layout.clone()).unwrap_or_default()
}

pub fn update(cx: &mut App, change: impl FnOnce(&mut WindowLayout)) {
    if !cx.has_global::<Arrangement>() {
        return;
    }
    cx.update_global(|this: &mut Arrangement, cx| {
        let before = this.layout.clone();
        change(&mut this.layout);
        if this.layout == before {
            return;
        }
        this.saving = Some(cx.spawn(async move |cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let saving = cx.update_global(|this: &mut Arrangement, cx| {
                let (layout, file) = (this.layout.clone(), this.file.clone());
                cx.background_spawn(async move { layout.save(&file) })
            });
            // Without the file the arrangement still lasts until the program closes.
            saving.await.ok();
            cx.update_global(|this: &mut Arrangement, _| this.saving = None);
        }));
    });
}

/// The size the user gave to a pane or column, at 100% scale.
pub fn size(name: &str, usual: f32, cx: &App) -> f32 {
    let given = cx.try_global::<Arrangement>().and_then(|this| this.layout.sizes.get(name));
    given.copied().unwrap_or(usual)
}

/// `None` goes back to the usual size.
pub fn set_size(name: &str, size: Option<f32>, cx: &mut App) {
    update(cx, |layout| match size {
        Some(size) => {
            layout.sizes.insert(name.to_owned(), size);
        }
        None => {
            layout.sizes.remove(name);
        }
    });
}

/// A pane with the size the user gave it. Its group needs [`remember`].
pub fn pane(
    name: &'static str,
    usual: f32,
    range: std::ops::Range<f32>,
    cx: &App,
) -> ResizablePanel {
    let size = size(name, usual, cx).clamp(range.start, range.end);
    resizable_panel()
        .size(ui_px(size, cx))
        .size_range(ui_px(range.start, cx)..ui_px(range.end, cx))
        .fixed()
}

/// Keeps the sizes of a group of panes as its dividers move. One name for each pane, in order;
/// `None` for the ones that only take what is left.
pub fn remember<const N: usize>(
    names: [Option<&'static str>; N],
) -> impl Fn(&Entity<ResizableState>, &mut Window, &mut App) + 'static {
    move |state, _, cx| {
        let unit = f32::from(ui_px(1., cx));
        let sizes: Vec<Pixels> = state.read(cx).sizes().clone();
        for (name, size) in names.iter().zip(sizes) {
            if let Some(name) = name {
                set_size(name, Some(f32::from(size) / unit), cx);
            }
        }
    }
}
