//! "Visualizar alterações" (OLARIA-043): what a refactoring changes, by project, file and change,
//! each with a box, and the picture of the selected one on the right.

use std::{collections::HashSet, path::PathBuf};

use gpui_kit::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::language::edit_plan::{DiffLine, EditPlan, FileKind};

use super::replace_preview::Checked;
use crate::{
    assets::AppIcon,
    theme::{accents, editor_background, ui},
};

#[derive(Debug, Clone, PartialEq)]
pub enum RefactorPreviewEvent {
    /// Only what is ticked.
    Apply(EditPlan),
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefactorRow {
    Project(usize),
    File(usize),
    /// The box of a file that changes place.
    Move(usize),
    /// File and change.
    Change(usize, usize),
}

/// A project and the files of the plan that are in it.
struct Group {
    name: SharedString,
    files: Vec<usize>,
}

pub struct RefactorPreview {
    root: PathBuf,
    title: SharedString,
    plan: EditPlan,
    groups: Vec<Group>,
    collapsed: HashSet<RefactorRow>,
    selected: RefactorRow,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
}

impl EventEmitter<RefactorPreviewEvent> for RefactorPreview {}
impl EventEmitter<PanelEvent> for RefactorPreview {}

impl RefactorPreview {
    /// `projects` are the names and folders of the solution's projects.
    pub fn new(
        root: PathBuf,
        title: impl Into<SharedString>,
        plan: EditPlan,
        projects: &[(String, PathBuf)],
        cx: &mut Context<Self>,
    ) -> Self {
        let mut groups: Vec<Group> = Vec::new();
        for (index, file) in plan.files.iter().enumerate() {
            // The innermost one, for a project inside another's folder.
            let project = projects
                .iter()
                .filter(|(_, dir)| file.path.starts_with(dir))
                .max_by_key(|(_, dir)| dir.components().count());
            let name = project.map_or("Arquivos", |(name, _)| name);
            match groups.iter_mut().find(|group| group.name == name) {
                Some(group) => group.files.push(index),
                None => {
                    groups.push(Group { name: name.to_owned().into(), files: vec![index] });
                }
            }
        }
        let mut this = Self {
            root,
            title: title.into(),
            plan,
            groups,
            collapsed: HashSet::new(),
            selected: RefactorRow::Project(0),
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        };
        // The first thing worth seeing.
        if let Some(row) = this.rows().into_iter().find(|row| matches!(row, RefactorRow::File(_))) {
            this.selected = row;
        }
        this
    }

    pub fn plan(&self) -> &EditPlan {
        &self.plan
    }

    pub fn rows(&self) -> Vec<RefactorRow> {
        let mut rows = Vec::new();
        for (index, group) in self.groups.iter().enumerate() {
            rows.push(RefactorRow::Project(index));
            if self.collapsed.contains(&RefactorRow::Project(index)) {
                continue;
            }
            for &file in &group.files {
                rows.push(RefactorRow::File(file));
                if self.collapsed.contains(&RefactorRow::File(file)) {
                    continue;
                }
                let planned = &self.plan.files[file];
                if matches!(planned.kind, FileKind::Moved { .. }) {
                    rows.push(RefactorRow::Move(file));
                }
                rows.extend((0..planned.changes.len()).map(|at| RefactorRow::Change(file, at)));
            }
        }
        rows
    }

    pub fn checked(&self, row: RefactorRow) -> Checked {
        let (ticked, total) = match row {
            RefactorRow::Project(group) => self.groups[group]
                .files
                .iter()
                .map(|file| self.plan.files[*file].count())
                .fold((0, 0), |(a, b), (c, d)| (a + c, b + d)),
            RefactorRow::File(file) => self.plan.files[file].count(),
            RefactorRow::Move(file) => {
                let moved =
                    matches!(self.plan.files[file].kind, FileKind::Moved { enabled: true, .. });
                (usize::from(moved), 1)
            }
            RefactorRow::Change(file, at) => {
                (usize::from(self.plan.files[file].changes[at].enabled), 1)
            }
        };
        match ticked {
            0 => Checked::None,
            _ if ticked == total => Checked::All,
            _ => Checked::Some,
        }
    }

    pub fn set_checked(&mut self, row: RefactorRow, on: bool, cx: &mut Context<Self>) {
        match row {
            RefactorRow::Project(group) => {
                for file in &self.groups[group].files {
                    self.plan.files[*file].set_enabled(on);
                }
            }
            RefactorRow::File(file) => self.plan.files[file].set_enabled(on),
            RefactorRow::Move(file) => {
                if let FileKind::Moved { enabled, .. } = &mut self.plan.files[file].kind {
                    *enabled = on;
                }
            }
            RefactorRow::Change(file, at) => self.plan.files[file].changes[at].enabled = on,
        }
        cx.notify();
    }

    pub fn select(&mut self, row: RefactorRow, cx: &mut Context<Self>) {
        self.selected = row;
        if let Some(at) = self.rows().iter().position(|it| *it == row) {
            self.scroll.scroll_to_item(at);
        }
        cx.notify();
    }

    fn toggle_collapsed(&mut self, row: RefactorRow, cx: &mut Context<Self>) {
        if !self.collapsed.remove(&row) {
            self.collapsed.insert(row);
            if !self.rows().contains(&self.selected) {
                self.selected = row;
            }
        }
        cx.notify();
    }

    fn apply(&self, cx: &mut Context<Self>) {
        let plan = self.plan.enabled();
        if !plan.is_empty() {
            cx.emit(RefactorPreviewEvent::Apply(plan));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows();
        let Some(at) = rows.iter().position(|row| *row == self.selected) else { return };
        let foldable = matches!(self.selected, RefactorRow::Project(_) | RefactorRow::File(_));
        let folded = self.collapsed.contains(&self.selected);
        match event.keystroke.key.as_str() {
            "up" => self.select(rows[at.saturating_sub(1)], cx),
            "down" => self.select(rows[(at + 1).min(rows.len() - 1)], cx),
            "right" if foldable && folded => self.toggle_collapsed(self.selected, cx),
            "left" if foldable && !folded => self.toggle_collapsed(self.selected, cx),
            "space" => {
                let on = self.checked(self.selected) != Checked::All;
                self.set_checked(self.selected, on, cx);
            }
            "enter" => self.apply(cx),
            "escape" => cx.emit(RefactorPreviewEvent::Cancel),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The name, the detail in gray and the icon of a row.
    fn describe(&self, row: RefactorRow) -> (String, String, Option<AppIcon>) {
        let relative =
            |path: &PathBuf| path.strip_prefix(&self.root).unwrap_or(path).display().to_string();
        match row {
            RefactorRow::Project(group) => {
                (self.groups[group].name.to_string(), String::new(), Some(AppIcon::Box))
            }
            RefactorRow::File(file) => {
                let file = &self.plan.files[file];
                let detail = match file.kind {
                    FileKind::Created => "novo",
                    FileKind::Moved { .. } => "movido",
                    FileKind::Changed => "",
                };
                (relative(&file.path), detail.into(), Some(AppIcon::DocumentText))
            }
            RefactorRow::Move(file) => {
                let from = relative(&self.plan.files[file].source().to_path_buf());
                ("Mudar de lugar".into(), format!("de {from}"), None)
            }
            RefactorRow::Change(file, at) => {
                let file = &self.plan.files[file];
                let change = &file.changes[at];
                if file.kind == FileKind::Created {
                    let lines = match change.added.lines().count() {
                        1 => "1 linha".to_owned(),
                        count => format!("{count} linhas"),
                    };
                    return ("Criar o arquivo".into(), lines, None);
                }
                // What tells one change from the next is the first line that is not empty.
                let text = change.added.lines().chain(change.removed.lines());
                let text = text.map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
                (format!("Linha {}", change.line + 1), text.to_owned(), None)
            }
        }
    }

    fn render_row(
        &self,
        index: usize,
        row: RefactorRow,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (label, detail, icon) = self.describe(row);
        let depth = match row {
            RefactorRow::Project(_) => 0.,
            RefactorRow::File(_) => 1.,
            RefactorRow::Move(_) | RefactorRow::Change(..) => 2.,
        };
        // Names repeat among files, so the label of a change says whose it is.
        let full = match row {
            RefactorRow::Move(file) | RefactorRow::Change(file, _) => {
                format!("{label} de {}", self.describe(RefactorRow::File(file)).0)
            }
            _ => label.clone(),
        };
        let checked = self.checked(row);
        let foldable = matches!(row, RefactorRow::Project(_) | RefactorRow::File(_));
        let folded = self.collapsed.contains(&row);
        let chevron = div().id(("refactor-fold", index)).flex_none().size(ui(16.));
        let chevron = match foldable {
            true => chevron
                .child(
                    Icon::new(match folded {
                        true => IconName::ChevronRight,
                        false => IconName::ChevronDown,
                    })
                    .size(ui(12.)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_collapsed(row, cx);
                })),
            false => chevron,
        };
        h_flex()
            .id(("refactor-row", index))
            .aria_label(format!("Alteração: {full}"))
            .flex_none()
            .w_full()
            .h(ui(24.))
            .pl(ui(8. + 18. * depth))
            .pr_2()
            .gap_1p5()
            .when(row == self.selected, |line| line.bg(cx.theme().list_active))
            .child(chevron)
            .child(
                Checkbox::new(("refactor-check", index))
                    .checked(checked == Checked::All)
                    .indeterminate(checked == Checked::Some)
                    .accessibility_label(format!("Aplicar {full}"))
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        this.set_checked(row, *checked, cx);
                    })),
            )
            .children(
                icon.map(|icon| Icon::new(icon).small().text_color(accents(cx).teal).flex_none()),
            )
            .child(
                div()
                    .flex_none()
                    .when(matches!(row, RefactorRow::Project(_)), |name| name.font_semibold())
                    .child(label),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(detail),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.focus_handle.focus(window, cx);
                this.select(row, cx);
            }))
            .test_support()
    }

    fn render_diff(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let picture = match self.selected {
            RefactorRow::Project(_) => Vec::new(),
            RefactorRow::File(file) | RefactorRow::Move(file) => self.plan.files[file].diff(None),
            RefactorRow::Change(file, at) => self.plan.files[file].diff(Some(at)),
        };
        let muted = cx.theme().muted_foreground;
        let (danger, success) = (cx.theme().danger, cx.theme().success);
        let lines = picture.into_iter().map(|line| {
            let (sign, text, color) = match line {
                DiffLine::Same(text) => (" ", text, None),
                DiffLine::Removed(text) => ("−", text, Some(danger)),
                DiffLine::Added(text) => ("+", text, Some(success)),
                DiffLine::Gap => ("", "⋯".to_owned(), None),
            };
            h_flex()
                .flex_none()
                .h(ui(20.))
                .px_2()
                .gap_2()
                .when_some(color, |line, color| line.bg(color.opacity(0.14)))
                .child(div().flex_none().w(ui(10.)).text_color(color.unwrap_or(muted)).child(sign))
                .child(div().flex_none().whitespace_nowrap().child(text))
        });
        v_flex()
            .id("refactor-diff")
            .flex_1()
            .min_w_0()
            .h_full()
            .py_1()
            .border_l_1()
            .border_color(cx.theme().border)
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(ui(12.))
            .overflow_y_scrollbar()
            .children(lines.collect::<Vec<_>>())
    }
}

impl BasePanel for RefactorPreview {
    fn panel_name(&self) -> &'static str {
        "refactor-preview"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for RefactorPreview {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        "Visualizar alterações"
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for RefactorPreview {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RefactorPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows().into_iter().enumerate();
        let rows: Vec<_> = rows.map(|(at, row)| self.render_row(at, row, cx)).collect();
        let (ticked, total) = self.plan.count();
        let count = match ticked {
            1 => format!("1 de {total} marcada"),
            _ => format!("{ticked} de {total} marcadas"),
        };
        v_flex()
            .id("refactor-preview")
            .key_context("RefactorPreview")
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key))
            .child(
                h_flex()
                    .flex_none()
                    .px_3()
                    .py_1()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(div().font_semibold().child(self.title.clone()))
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(count))
                    .child(
                        Button::new("refactor-cancel")
                            .small()
                            .outline()
                            .label("Cancelar")
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(RefactorPreviewEvent::Cancel);
                            })),
                    )
                    .child(
                        Button::new("refactor-apply")
                            .small()
                            .primary()
                            .label("Aplicar")
                            .disabled(ticked == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(
                        div()
                            .relative()
                            .w_2_5()
                            .h_full()
                            .child(
                                v_flex()
                                    .id("refactor-rows")
                                    .size_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scroll)
                                    .children(rows),
                            )
                            .vertical_scrollbar(&self.scroll),
                    )
                    .child(self.render_diff(cx)),
            )
    }
}
