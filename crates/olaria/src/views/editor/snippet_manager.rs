//! "Gerenciador de trechos de código" (`Ctrl+K, Ctrl+B`), as in Visual Studio: the snippets of
//! each folder on the left, the chosen one's details on the right, and "Importar...".

use std::path::PathBuf;

use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::editing::snippets::{Snippet, SnippetSource};

use crate::{
    assets::AppIcon,
    integrations::snippets::Snippets,
    theme::{accents, ui},
};

/// The language the manager shows. Olaria has snippets only for C# for now.
const LANGUAGE: &str = "csharp";

pub struct SnippetManager {
    snippets: Vec<Snippet>,
    selected: usize,
    /// Folders closed in the tree: Olaria's and the user's.
    closed: [bool; 2],
    /// The result of the last import, good or bad.
    note: Option<(SharedString, bool)>,
}

impl SnippetManager {
    pub fn new(cx: &App) -> Self {
        let mut manager =
            Self { snippets: Vec::new(), selected: 0, closed: [false; 2], note: None };
        manager.load(cx);
        manager
    }

    fn load(&mut self, cx: &App) {
        let Some(store) = Snippets::get(cx) else { return };
        let mut snippets: Vec<Snippet> =
            store.catalog().for_language(LANGUAGE).into_iter().cloned().collect();
        // The user's folder after Olaria's, as in Visual Studio's "My Code Snippets".
        snippets.sort_by_key(|snippet| matches!(snippet.source, SnippetSource::User(_)));
        self.snippets = snippets;
        self.selected = self.selected.min(self.snippets.len().saturating_sub(1));
    }

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Importar".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            this.update(cx, |this, cx| this.import_files(paths, cx)).ok();
        })
        .detach();
    }

    /// Copies the files into the user's folder and shows them.
    pub fn import_files(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut imported = Vec::new();
        for file in &files {
            match Snippets::import(file, cx) {
                Ok(copied) => imported.push(copied),
                Err(error) => {
                    let name = file.file_name().map(|name| name.to_string_lossy().into_owned());
                    let message =
                        format!("{} não foi importado: {error}", name.unwrap_or_default());
                    self.note = Some((message.into(), false));
                    self.load(cx);
                    cx.notify();
                    return;
                }
            }
        }
        self.load(cx);
        if let Some(position) = self.snippets.iter().position(|snippet| {
            matches!(&snippet.source, SnippetSource::User(path) if imported.contains(path))
        }) {
            self.selected = position;
        }
        let message = match imported.len() {
            1 => "1 trecho importado para Meus trechos.".to_owned(),
            count => format!("{count} trechos importados para Meus trechos."),
        };
        self.note = Some((message.into(), true));
        cx.notify();
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (teal, amber) = (accents(cx).teal, accents(cx).amber);
        let muted = cx.theme().muted_foreground;
        let closed = self.closed;
        let folder = |slot: usize, label: &'static str, cx: &mut Context<Self>| {
            let chevron = if closed[slot] { IconName::ChevronRight } else { IconName::ChevronDown };
            h_flex()
                .id(("snippet-folder", slot))
                .aria_label(label)
                .test_support()
                .gap_1()
                .px_2()
                .py_1()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.closed[slot] = !this.closed[slot];
                    cx.notify();
                }))
                .child(Icon::new(chevron).xsmall().text_color(muted))
                .child(Icon::new(AppIcon::FolderOpen).small().text_color(amber))
                .child(div().font_semibold().child(label))
        };
        let mut list = v_flex().py_1().child(folder(0, "Olaria", cx));
        let mut user_shown = false;
        for (index, snippet) in self.snippets.iter().enumerate() {
            let slot = usize::from(matches!(snippet.source, SnippetSource::User(_)));
            if slot == 1 && !user_shown {
                user_shown = true;
                list = list.child(folder(1, "Meus trechos", cx));
            }
            if closed[slot] {
                continue;
            }
            let row = div()
                .id(("snippet-row", index))
                .aria_label(SharedString::from(snippet.title.clone()))
                .test_support()
                .pl(ui(40.))
                .pr_2()
                .py(ui(2.))
                .cursor_pointer()
                .when(index == self.selected, |row| row.bg(cx.theme().accent))
                .hover(|style| style.bg(cx.theme().accent))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = index;
                    cx.notify();
                }))
                .child(
                    h_flex()
                        .gap_2()
                        .child(Icon::new(AppIcon::Snippet).small().text_color(teal))
                        .child(div().flex_1().truncate().child(snippet.title.clone())),
                );
            list = list.child(row);
        }
        if !user_shown {
            list = list.child(folder(1, "Meus trechos", cx)).when(!closed[1], |list| {
                list.child(
                    div().pl(ui(40.)).py_1().text_color(muted).child("Nenhum trecho importado."),
                )
            });
        }
        div()
            .id("snippet-manager-list")
            .w(ui(260.))
            .h(ui(380.))
            .overflow_y_scroll()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .child(list)
    }

    fn render_details(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let muted = cx.theme().muted_foreground;
        let Some(snippet) = self.snippets.get(self.selected) else {
            return v_flex().flex_1().into_any_element();
        };
        let field = |label: &'static str, value: String| {
            v_flex()
                .gap(ui(2.))
                .child(div().text_color(muted).child(label))
                .child(div().whitespace_normal().child(value))
        };
        let kinds = match (snippet.kinds.expansion, snippet.kinds.surrounds_with) {
            (true, true) => "Expansão, Envolver com",
            (false, true) => "Envolver com",
            _ => "Expansão",
        };
        let location = match &snippet.source {
            SnippetSource::Builtin => "Trechos da Olaria".to_owned(),
            SnippetSource::User(path) => path.display().to_string(),
        };
        let shortcut = snippet.shortcut.clone().unwrap_or_else(|| "(nenhum)".into());
        v_flex()
            .id("snippet-details")
            .flex_1()
            .gap_3()
            .child(div().text_size(ui(15.)).font_semibold().child(snippet.title.clone()))
            .child(
                v_flex().gap(ui(2.)).child(div().text_color(muted).child("Descrição")).child(
                    div()
                        .id("snippet-description")
                        .aria_label(SharedString::from(snippet.description.clone()))
                        .test_support()
                        .whitespace_normal()
                        .child(snippet.description.clone()),
                ),
            )
            .child(field("Atalho", shortcut))
            .child(field("Tipo de trecho", kinds.to_owned()))
            .child(field("Autor", snippet.author.clone()))
            .when(!snippet.imports.is_empty(), |details| {
                details.child(field("Importações", snippet.imports.join(", ")))
            })
            .child(field("Local", location))
            .into_any_element()
    }
}

impl Render for SnippetManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let folder = Snippets::get(cx).map(|store| store.folder().display().to_string());
        let note = self.note.clone().map(|(text, ok)| {
            let color = if ok { accents(cx).olive } else { cx.theme().danger };
            div()
                .id("snippet-manager-note")
                .aria_label(text.clone())
                .test_support()
                .text_color(color)
                .child(text)
        });
        v_flex()
            .gap_3()
            .text_size(ui(13.))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().text_color(cx.theme().muted_foreground).child("Linguagem:"))
                    .child(div().font_semibold().child("C#")),
            )
            .child(
                h_flex()
                    .gap_4()
                    .items_start()
                    .child(self.render_list(cx))
                    .child(self.render_details(cx)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("snippet-import")
                            .outline()
                            .small()
                            .icon(Icon::new(AppIcon::Import))
                            .label("Importar...")
                            .on_click(cx.listener(|this, _, window, cx| this.import(window, cx))),
                    )
                    .children(folder.map(|folder| {
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(format!("Meus trechos: {folder}"))
                    })),
            )
            .children(note)
    }
}

/// Opens the manager as a dialog, with "Fechar".
pub fn open(window: &mut Window, cx: &mut App) {
    use gpui_kit::component::{WindowExt as _, dialog::DialogFooter};
    let manager: Entity<SnippetManager> = cx.new(|cx| SnippetManager::new(cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let close = Button::new("snippet-manager-close")
            .primary()
            .label("Fechar")
            .on_click(|_, window, cx| window.close_dialog(cx));
        dialog
            .w(crate::theme::ui_px(780., cx))
            .title("Gerenciador de trechos de código")
            .child(manager.clone())
            .footer(DialogFooter::new().child(close))
    });
}
