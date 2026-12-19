//! Preview of a replacement in many files: one row per file and per match, each with a box.

use std::{collections::HashSet, path::Path};

use gpui_kit::{
    Context, FontWeight, HighlightStyle, InteractiveElement as _, IntoElement, ParentElement as _,
    StrikethroughStyle, Styled as _, StyledText,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use olaria_core::editing::replace::{FileReplace, ReplacePlan};

use super::find::{FindEvent, FindPanel};
use crate::{
    assets::AppIcon,
    theme::{accents, ui},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewRow {
    File(usize),
    /// File and match.
    Edit(usize, usize),
}

/// Whether a box is checked, empty or partly checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
    All,
    None,
    Some,
}

#[derive(Debug, Clone, Default)]
pub struct Preview {
    plan: ReplacePlan,
    collapsed: HashSet<usize>,
    rows: Vec<PreviewRow>,
}

impl Preview {
    pub fn new(plan: ReplacePlan) -> Self {
        let mut preview = Self { plan, ..Self::default() };
        preview.rebuild();
        preview
    }

    fn rebuild(&mut self) {
        self.rows.clear();
        for (index, file) in self.plan.files.iter().enumerate() {
            self.rows.push(PreviewRow::File(index));
            if !self.collapsed.contains(&index) {
                self.rows.extend((0..file.edits.len()).map(|edit| PreviewRow::Edit(index, edit)));
            }
        }
    }

    pub fn plan(&self) -> &ReplacePlan {
        &self.plan
    }

    pub fn rows(&self) -> &[PreviewRow] {
        &self.rows
    }

    pub fn file(&self, index: usize) -> &FileReplace {
        &self.plan.files[index]
    }

    pub fn is_collapsed(&self, file: usize) -> bool {
        self.collapsed.contains(&file)
    }

    pub fn toggle_collapsed(&mut self, file: usize) {
        if !self.collapsed.remove(&file) {
            self.collapsed.insert(file);
        }
        self.rebuild();
    }

    pub fn checked(&self, file: usize) -> Checked {
        let edits = &self.plan.files[file].edits;
        match edits.iter().filter(|edit| edit.enabled).count() {
            0 => Checked::None,
            count if count == edits.len() => Checked::All,
            _ => Checked::Some,
        }
    }

    /// Checks or clears all of a file's matches.
    pub fn set_file(&mut self, file: usize, enabled: bool) {
        for edit in &mut self.plan.files[file].edits {
            edit.enabled = enabled;
        }
    }

    pub fn set_edit(&mut self, file: usize, edit: usize, enabled: bool) {
        self.plan.files[file].edits[edit].enabled = enabled;
    }

    /// What applying replaces: the checked matches, in the files that still have any.
    pub fn to_apply(&self) -> ReplacePlan {
        let files = self
            .plan
            .files
            .iter()
            .filter(|file| file.enabled().next().is_some())
            .map(|file| FileReplace { edits: file.enabled().cloned().collect(), ..file.clone() })
            .collect();
        ReplacePlan { files, skipped: self.plan.skipped }
    }

    /// Leaves these files out, as after "Skip these".
    pub fn drop_files(&mut self, paths: &[impl AsRef<Path>]) {
        self.plan.files.retain(|file| !paths.iter().any(|path| path.as_ref() == file.path));
        self.collapsed.clear();
        self.rebuild();
    }

    pub fn summary(&self) -> String {
        let plural = |count: usize, one: &str, many: &str| match count {
            1 => format!("1 {one}"),
            _ => format!("{count} {many}"),
        };
        if self.plan.files.is_empty() {
            return "Nada para substituir".into();
        }
        let mut text = format!(
            "{} em {} · {}",
            plural(self.plan.matches(), "ocorrência", "ocorrências"),
            plural(self.plan.files.len(), "arquivo", "arquivos"),
            plural(self.plan.enabled(), "marcada", "marcadas"),
        );
        if self.plan.skipped > 0 {
            text.push_str(&format!(
                " · {} pulado{} (binário ou maior que 10 MB)",
                plural(self.plan.skipped, "arquivo", "arquivos"),
                if self.plan.skipped == 1 { "" } else { "s" },
            ));
        }
        text
    }
}

impl FindPanel {
    pub(super) fn render_preview(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let Some(preview) = &self.preview else { return v_flex() };
        let summary = preview.summary();
        let can_apply = preview.plan().enabled() > 0;
        let list = uniform_list(
            "replace-preview",
            preview.rows().len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.map(|index| this.render_preview_row(index, cx)).collect::<Vec<_>>()
            }),
        )
        .flex_1();
        v_flex().flex_1().min_h_0().children(self.render_changed(cx)).child(list).child(
            h_flex()
                .flex_none()
                .px_3()
                .py_1p5()
                .gap_3()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(summary))
                .child(div().flex_1())
                .child(
                    Button::new("replace-apply")
                        .small()
                        .primary()
                        .label("Aplicar substituição")
                        .disabled(!can_apply)
                        .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                ),
        )
    }

    pub(super) fn render_changed(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if self.changed.is_empty() {
            return None;
        }
        let names: Vec<_> = self
            .changed
            .iter()
            .map(|path| path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned())
            .collect();
        let message = match names.len() {
            1 => format!("1 arquivo mudou depois da prévia e não foi alterado: {}.", names[0]),
            count => format!(
                "{count} arquivos mudaram depois da prévia e não foram alterados: {}.",
                names.join(", ")
            ),
        };
        Some(
            h_flex()
                .flex_none()
                .mx_3()
                .mb_1()
                .px_2p5()
                .py_1()
                .gap_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().warning.opacity(0.14))
                .child(Icon::new(AppIcon::Warning).small().text_color(cx.theme().warning))
                .child(div().flex_1().min_w_0().text_xs().child(message))
                .child(
                    Button::new("replace-skip-changed")
                        .small()
                        .outline()
                        .label("Pular esses")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let changed = std::mem::take(&mut this.changed);
                            this.update_preview(|preview| preview.drop_files(&changed), cx);
                            // Without a preview the rest was already applied: only the notice goes.
                            this.apply(cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("replace-redo-preview")
                        .small()
                        .primary()
                        .label("Refazer prévia")
                        .on_click(cx.listener(|this, _, _, cx| this.redo_preview(cx))),
                ),
        )
    }

    fn render_preview_row(&self, index: usize, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let Some(preview) = &self.preview else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        match preview.rows()[index] {
            PreviewRow::File(file) => {
                let replace = preview.file(file);
                let label = replace.path.strip_prefix(&self.root).unwrap_or(&replace.path);
                let label = label.display().to_string();
                let checked = preview.checked(file);
                let count = match replace.edits.len() {
                    1 => "1 ocorrência".to_owned(),
                    count => format!("{count} ocorrências"),
                };
                h_flex()
                    .id(("replace-file", index))
                    .h(ui(26.))
                    .px_3()
                    .gap_2()
                    .child(
                        Checkbox::new(("replace-file-check", index))
                            .checked(checked == Checked::All)
                            .indeterminate(checked == Checked::Some)
                            .accessibility_label(format!("Substituir em {label}"))
                            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                let checked = *checked;
                                this.update_preview(|preview| preview.set_file(file, checked), cx);
                            })),
                    )
                    .child(
                        Button::new(("replace-file-fold", index))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(match preview.is_collapsed(file) {
                                true => IconName::ChevronRight,
                                false => IconName::ChevronDown,
                            }))
                            .accessibility_label(format!("Mostrar ou ocultar {label}"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.update_preview(|preview| preview.toggle_collapsed(file), cx);
                            })),
                    )
                    .child(Icon::new(AppIcon::DocumentText).small().text_color(accents(cx).teal))
                    .child(div().font_semibold().child(label))
                    .child(div().text_xs().text_color(muted).child(count))
                    .into_any_element()
            }
            PreviewRow::Edit(file, at) => {
                let replace = preview.file(file);
                let edit = &replace.edits[at];
                let path = replace.path.clone();
                let text = format!("{}{}{}{}", edit.prefix, edit.before, edit.after, edit.suffix);
                let old = edit.prefix.len()..edit.prefix.len() + edit.before.len();
                let new = old.end..old.end + edit.after.len();
                let removed = HighlightStyle {
                    color: Some(cx.theme().danger),
                    background_color: Some(cx.theme().danger.opacity(0.14)),
                    strikethrough: Some(StrikethroughStyle {
                        thickness: px(1.),
                        color: Some(cx.theme().danger),
                    }),
                    ..Default::default()
                };
                let added = HighlightStyle {
                    color: Some(cx.theme().success),
                    background_color: Some(cx.theme().success.opacity(0.16)),
                    font_weight: Some(FontWeight::BOLD),
                    ..Default::default()
                };
                // A replacement with line breaks would push the following rows.
                let text = text.replace('\n', "⏎");
                let styled =
                    StyledText::new(text.clone()).with_highlights([(old, removed), (new, added)]);
                let (line, column) = (edit.line, edit.column);
                let label = format!("Linha {}: {} por {}", line + 1, edit.before, edit.after);
                h_flex()
                    .id(("replace-edit", index))
                    .h(ui(24.))
                    .pl(ui(44.))
                    .pr_3()
                    .gap_3()
                    .child(
                        Checkbox::new(("replace-edit-check", index))
                            .checked(edit.enabled)
                            .accessibility_label(format!("Substituir na linha {}", line + 1))
                            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                let checked = *checked;
                                this.update_preview(
                                    |preview| preview.set_edit(file, at, checked),
                                    cx,
                                );
                            })),
                    )
                    .child(
                        Button::new(("replace-edit-open", index))
                            .ghost()
                            .flex_1()
                            .min_w_0()
                            .h(ui(22.))
                            .rounded(px(0.))
                            .justify_start()
                            .accessibility_label(label)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(FindEvent::Open(path.clone(), (line, column)));
                            }))
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_3()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_xs()
                                    .when(!edit.enabled, |row| row.opacity(0.55))
                                    .child(
                                        div()
                                            .flex_none()
                                            .w(ui(40.))
                                            .text_right()
                                            .text_color(muted)
                                            .child((line + 1).to_string()),
                                    )
                                    .child(div().flex_1().min_w_0().truncate().child(styled)),
                            ),
                    )
                    .into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use olaria_core::editing::replace::ReplaceEdit;

    use super::*;

    fn edit(line: u32) -> ReplaceEdit {
        ReplaceEdit {
            range: 0..1,
            line,
            column: 0,
            prefix: String::new(),
            before: "a".into(),
            after: "b".into(),
            suffix: String::new(),
            enabled: true,
        }
    }

    fn preview() -> Preview {
        let file = |name: &str, lines: u32| FileReplace {
            path: PathBuf::from(name),
            hash_before: 0,
            edits: (0..lines).map(edit).collect(),
        };
        Preview::new(ReplacePlan { files: vec![file("a.cs", 2), file("b.cs", 1)], skipped: 1 })
    }

    #[test]
    fn rows_follow_collapsing() {
        let mut preview = preview();
        assert_eq!(preview.rows().len(), 5);
        preview.toggle_collapsed(0);
        assert_eq!(
            preview.rows(),
            [PreviewRow::File(0), PreviewRow::File(1), PreviewRow::Edit(1, 0)]
        );
    }

    #[test]
    fn only_checked_matches_are_applied() {
        let mut preview = preview();
        preview.set_edit(0, 1, false);
        assert_eq!(preview.checked(0), Checked::Some);
        preview.set_file(1, false);
        assert_eq!(preview.checked(1), Checked::None);
        let plan = preview.to_apply();
        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.files[0].edits.len(), 1);
        assert_eq!(
            preview.summary(),
            "3 ocorrências em 2 arquivos · 1 marcada · 1 arquivo pulado (binário ou maior que 10 MB)"
        );
    }

    #[test]
    fn skipping_changed_files_removes_them() {
        let mut preview = preview();
        preview.drop_files(&["a.cs"]);
        assert_eq!(preview.plan().files.len(), 1);
        assert_eq!(preview.rows().len(), 2);
    }
}
