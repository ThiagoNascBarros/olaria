//! The merge editor (OLARIA-060): "Entrada" and "Atual" side by side and the result below, with
//! the same lines at the same height in the three.

mod pane;
mod view;

use std::path::{Path, PathBuf};

use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Window,
    component::{
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        input::{EditorState, InputEvent},
    },
};
use olaria_core::vcs::git::{
    ConflictFile, ConflictKind, Merge, MergeSide, RegionKind, SideNames, Versions,
};

use super::GitEvent;
use crate::views::editor::document::language_of;
use pane::Pane;

/// The editors, and where each one is in the arrays.
const INCOMING: usize = 0;
const CURRENT: usize = 1;
const RESULT: usize = 2;

/// Lines left above a conflict when going to it.
const LINES_ABOVE: usize = 3;

/// What waits for an answer, on top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asking {
    /// Saving with conflicts still marked.
    Save,
    /// Closing with work that is nowhere else.
    Close,
}

struct Text {
    versions: Versions,
    merge: Merge,
    /// The merge as it was when opened: what differs would be lost when closing.
    opened: Merge,
    panes: [Pane; 3],
    ignore_space: bool,
    /// The conflict the arrows went to.
    at: Option<usize>,
    _subscriptions: Vec<Subscription>,
}

enum Body {
    Text(Box<Text>),
    /// There is nothing to edit: the file is taken whole or goes away.
    Missing(MergeSide),
    NotText,
}

pub struct MergePanel {
    path: PathBuf,
    names: SideNames,
    body: Body,
    asking: Option<Asking>,
    focus_handle: FocusHandle,
}

impl EventEmitter<GitEvent> for MergePanel {}
impl EventEmitter<PanelEvent> for MergePanel {}

fn build_merge(versions: &Versions, ignore_space: bool) -> Merge {
    let Versions { base, current, incoming, .. } = versions;
    Merge::new(base, current, incoming, ignore_space)
}

impl MergePanel {
    pub fn new(
        path: PathBuf,
        conflict: ConflictFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let body = match conflict.kind {
            ConflictKind::Text(versions) => Self::open_text(*versions, window, cx),
            ConflictKind::Missing(side) => Body::Missing(side),
            ConflictKind::NotText => Body::NotText,
        };
        let mut this = Self {
            path,
            names: conflict.names,
            body,
            asking: None,
            focus_handle: cx.focus_handle(),
        };
        this.arrange(cx);
        this
    }

    fn open_text(versions: Versions, window: &mut Window, cx: &mut Context<Self>) -> Body {
        let mut merge = build_merge(&versions, false);
        merge.resume(&versions.text);
        let language = language_of(&versions.document);
        let texts = [versions.incoming.clone(), versions.current.clone(), merge.text()];
        let panes = texts.map(|text| Pane::new(language, text, window, cx));
        let mut subscriptions: Vec<_> = (0..panes.len())
            .map(|index| {
                cx.observe(&panes[index].editor, move |this, _, cx| this.after_scroll(index, cx))
            })
            .collect();
        let result = &panes[RESULT].editor;
        subscriptions.push(cx.subscribe(result, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.after_edit(cx);
            }
        }));
        Body::Text(Box::new(Text {
            versions,
            opened: merge.clone(),
            merge,
            panes,
            ignore_space: false,
            at: None,
            _subscriptions: subscriptions,
        }))
    }

    fn text(&self) -> Option<&Text> {
        match &self.body {
            Body::Text(text) => Some(text),
            _ => None,
        }
    }

    fn text_mut(&mut self) -> Option<&mut Text> {
        match &mut self.body {
            Body::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn merge(&self) -> Option<&Merge> {
        self.text().map(|text| &text.merge)
    }

    /// The editors of "Entrada", "Atual" and the result, in this order.
    pub fn editors(&self) -> Option<[&Entity<EditorState>; 3]> {
        self.text().map(|text| text.panes.each_ref().map(|pane| &pane.editor))
    }

    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    /// Whether something was solved here and is nowhere else.
    pub fn is_changed(&self) -> bool {
        self.text().is_some_and(|text| text.merge != text.opened)
    }

    /// Marks and aligns the lines again.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        if let Some(Text { merge, panes, .. }) = self.text() {
            for (index, pane) in panes.iter().enumerate() {
                pane.arrange(pane::layout(merge, index), cx);
            }
        }
        cx.notify();
    }

    /// The three scroll together.
    fn after_scroll(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(text) = self.text_mut() else { return };
        if let Some(offset) = text.panes[index].scrolled(cx) {
            for (other, pane) in text.panes.iter_mut().enumerate() {
                if other != index {
                    pane.follow(offset, cx);
                }
            }
        }
        cx.notify();
    }

    fn after_edit(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.text_mut() else { return };
        let written = text.panes[RESULT].editor.read(cx).value();
        if written != text.merge.text() {
            text.merge.set_text(&written);
            self.asking = None;
            self.arrange(cx);
        }
    }

    /// Changes the merge and shows its result.
    fn change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Merge),
    ) {
        let Some(text) = self.text_mut() else { return };
        change(&mut text.merge);
        let result = text.merge.text();
        text.panes[RESULT].write(&result, window, cx);
        self.asking = None;
        self.arrange(cx);
    }

    pub fn toggle(
        &mut self,
        index: usize,
        side: MergeSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change(window, cx, |merge| merge.toggle(index, side));
    }

    fn set_ignore_space(&mut self, ignore: bool, cx: &mut Context<Self>) {
        let Some(text) = self.text_mut() else { return };
        text.ignore_space = ignore;
        // What was solved goes on as it is.
        let written = text.merge.text();
        let is_changed = text.merge != text.opened;
        text.merge = build_merge(&text.versions, ignore);
        text.opened = text.merge.clone();
        if is_changed {
            text.merge.set_text(&written);
        }
        self.arrange(cx);
    }

    /// Goes to the next or the previous conflict that waits, or to any when none does.
    pub fn step(&mut self, next: bool, cx: &mut Context<Self>) {
        let Some(text) = self.text_mut() else { return };
        let is_done = text.merge.pending() == 0;
        let places: Vec<_> = text
            .merge
            .conflicts()
            .filter(|(_, region)| is_done || region.is_pending())
            .map(|(index, _)| index)
            .collect();
        let at = text.at;
        let target = match next {
            true => places.iter().find(|index| at.is_none_or(|at| **index > at)).or(places.first()),
            false => places
                .iter()
                .rev()
                .find(|index| at.is_some_and(|at| **index < at))
                .or(places.last()),
        };
        let Some(target) = target.copied() else { return };
        text.at = Some(target);
        let row = pane::row_of(&text.merge, target).saturating_sub(LINES_ABOVE);
        let line = text.merge.regions()[target].result.start;
        text.panes[RESULT].go_to(line, row, cx);
        let offset = text.panes[RESULT].offset_of(row, cx);
        for pane in &mut text.panes[..RESULT] {
            pane.follow(offset, cx);
        }
        cx.notify();
    }

    fn accept(&mut self, anyway: bool, cx: &mut Context<Self>) {
        let Some(text) = self.text() else { return };
        let solved = text.merge.pending() == 0;
        if !solved && !anyway {
            self.asking = Some(Asking::Save);
            return cx.notify();
        }
        let SideNames { incoming, current } = &self.names;
        let event = GitEvent::AcceptMerge {
            path: self.path.clone(),
            document: Box::new(text.versions.document.clone()),
            text: text.merge.marked_text(current, "base", incoming),
            solved,
        };
        self.asking = None;
        cx.emit(event);
        cx.notify();
    }

    /// Closes the tab, or asks first when that would lose something.
    pub fn request_close(&mut self, cx: &mut Context<Self>) {
        match self.is_changed() {
            true => self.asking = Some(Asking::Close),
            false => cx.emit(GitEvent::CloseMerge(self.path.clone())),
        }
        cx.notify();
    }
}

impl BasePanel for MergePanel {
    fn panel_name(&self) -> &'static str {
        "merge"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for MergePanel {
    /// The name on the document tab bar, which draws its own tabs.
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(format!("{} (Mesclando)", self.name()).into())
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for MergePanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// What a line of the versions says by its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// A conflict that waits.
    Pending,
    /// A conflict solved with these lines.
    Picked,
    /// A conflict solved without them.
    Left,
    /// Changed by one side only, or the same way by both.
    Joined,
}

fn mark_of(region: &olaria_core::vcs::git::Region, pane: usize) -> Option<Mark> {
    let side = match pane {
        INCOMING => Some(MergeSide::Incoming),
        CURRENT => Some(MergeSide::Current),
        _ => None,
    };
    Some(match region.kind {
        RegionKind::Same => return None,
        RegionKind::Conflict if region.is_pending() => Mark::Pending,
        RegionKind::Conflict => match side {
            Some(side) if !region.picks.contains(&side) => Mark::Left,
            _ => Mark::Picked,
        },
        RegionKind::Current if side == Some(MergeSide::Incoming) => return None,
        RegionKind::Incoming if side == Some(MergeSide::Current) => return None,
        _ => Mark::Joined,
    })
}
