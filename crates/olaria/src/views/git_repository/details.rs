//! What a commit is, with the files it changed.

use std::{collections::BTreeMap, path::PathBuf};

use gpui_kit::{
    AnyElement, ClipboardItem, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use jiff::tz::TimeZone;
use olaria_core::vcs::git::{Change, CommitDetails};

use super::{GitEvent, GitRepositoryPanel};
use crate::{
    assets::AppIcon,
    theme::{accents, ui},
    views::editor::{DiffSource, change_color},
};

/// The files of each folder, in order.
fn by_folder(files: &[Change]) -> BTreeMap<PathBuf, Vec<Change>> {
    let mut folders: BTreeMap<PathBuf, Vec<Change>> = BTreeMap::new();
    for change in files {
        let folder = change.path.parent().unwrap_or(&change.path).to_path_buf();
        folders.entry(folder).or_default().push(change.clone());
    }
    folders
}

impl GitRepositoryPanel {
    pub(super) fn render_details(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(details) = self.details.clone() else {
            let muted = cx.theme().muted_foreground;
            return div().p_3().text_color(muted).child("Lendo o commit...").into_any_element();
        };
        let commit = details.commit.clone();
        let muted = cx.theme().muted_foreground;
        let time = |at: jiff::Timestamp| {
            at.to_zoned(TimeZone::system()).strftime("%d/%m/%Y %H:%M").to_string()
        };
        let hash = commit.hash.clone();
        let body = details.message.split_once('\n').map(|(_, body)| body.trim().to_owned());
        let title = h_flex()
            .items_start()
            .gap_2()
            .child(
                div()
                    .id("commit-title")
                    .aria_label(format!("Assunto: {}", commit.subject))
                    .flex_1()
                    .min_w_0()
                    .font_semibold()
                    .child(commit.subject.clone())
                    .test_support(),
            )
            .child(
                Button::new("close-details")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AppIcon::Dismiss).size(ui(10.)))
                    .accessibility_label("Fechar os detalhes")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.details = None;
                        this.reading_details = None;
                        cx.notify();
                    })),
            );
        let id = h_flex()
            .gap_1()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(hash.clone()),
            )
            .child(
                Button::new("copy-hash")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AppIcon::Copy))
                    .tooltip("Copiar o ID")
                    .accessibility_label("Copiar o ID do commit")
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(hash.clone()));
                    }),
            );
        let mut lines =
            vec![format!("{} <{}>, {}", commit.author, details.author_email, time(commit.time))];
        // As in Visual Studio, only when it was someone else, or at another time.
        if details.committer != commit.author || details.committed != commit.time {
            lines.push(format!(
                "Confirmado por {}, {}",
                details.committer,
                time(details.committed)
            ));
        }
        v_flex()
            .id("commit-details")
            .size_full()
            .border_l_1()
            .border_t_1()
            .border_color(cx.theme().border)
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .child(title)
                    .child(id)
                    .children(self.render_parents(&details, cx))
                    .children(lines.into_iter().map(|line| div().text_color(muted).child(line)))
                    .children(body.filter(|body| !body.is_empty()).map(|body| div().child(body)))
                    .child(self.render_files(&details, cx)),
            )
            .into_any_element()
    }

    fn render_parents(
        &self,
        details: &CommitDetails,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let label = match details.parents.len() {
            0 => return None,
            1 => "Pai:",
            _ => "Pais:",
        };
        let links = details.parents.iter().enumerate().map(|(index, parent)| {
            let (parent, short) = (parent.clone(), parent.get(..7).unwrap_or(parent).to_owned());
            Button::new(("parent", index))
                .link()
                .xsmall()
                .label(short.clone())
                .accessibility_label(format!("Pai {short}"))
                .on_click(cx.listener(move |this, _, _, cx| this.select(parent.clone(), cx)))
        });
        let muted = cx.theme().muted_foreground;
        Some(h_flex().gap_1().child(div().text_color(muted).child(label)).children(links))
    }

    fn render_files(
        &self,
        details: &CommitDetails,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let commit = details.commit.clone();
        let all = commit.clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut index = 0;
        for (folder, files) in by_folder(&details.files) {
            let is_root = folder.as_os_str().is_empty();
            if !is_root {
                rows.push(
                    h_flex()
                        .h(ui(22.))
                        .gap_1()
                        .child(Icon::new(AppIcon::Folder).small().text_color(accents(cx).amber))
                        .child(div().min_w_0().truncate().child(folder.display().to_string()))
                        .into_any_element(),
                );
            }
            for change in files {
                rows.push(self.render_file(index, is_root, &commit, change, cx));
                index += 1;
            }
        }
        v_flex()
            .pt_2()
            .child(
                h_flex()
                    .pb_1()
                    .child(
                        div()
                            .flex_1()
                            .font_semibold()
                            .child(format!("Arquivos ({})", details.files.len())),
                    )
                    .child(
                        Button::new("whole-diff")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(AppIcon::Compare))
                            .label("Ver tudo")
                            .accessibility_label("Ver todas as diferenças do commit")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(GitEvent::ShowDiff(DiffSource::Commit(all.clone())));
                            })),
                    ),
            )
            .children(rows)
    }

    fn render_file(
        &self,
        index: usize,
        is_root: bool,
        commit: &olaria_core::vcs::git::Commit,
        change: Change,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = change.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let is_selected = self.file.as_ref() == Some(&change.path);
        let commit = commit.clone();
        h_flex()
            .id(("commit-file", index))
            .aria_label(format!("Arquivo do commit: {name}"))
            .h(ui(22.))
            .pl(ui(if is_root { 2. } else { 18. }))
            .gap_2()
            .when(is_selected, |row| row.bg(cx.theme().list_active))
            .when(!is_selected, |row| row.hover(|it| it.bg(cx.theme().list_hover)))
            .child(
                div()
                    .flex_none()
                    .w(ui(12.))
                    .font_semibold()
                    .text_color(change_color(change.kind, cx))
                    .child(change.kind.letter()),
            )
            .child(div().min_w_0().truncate().child(name))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.file = Some(change.path.clone());
                let source = DiffSource::CommitFile(commit.clone(), change.clone());
                cx.emit(GitEvent::ShowDiff(source));
                cx.notify();
            }))
            .test_support()
            .into_any_element()
    }
}
