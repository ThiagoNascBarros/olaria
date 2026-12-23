//! The bars above the text of the data editors (OLARIA-039): the schema of a JSON or YAML file,
//! and the formatting and preview buttons of Markdown.

use gpui_kit::{
    Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, WeakEntity, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
    },
    div,
};
use olaria_core::language::data::{markdown::Format, schemas};

use super::{DocumentEvent, DocumentPanel};
use crate::{assets::AppIcon, integrations::data::DataSupport};

fn bar() -> gpui_kit::Div {
    h_flex().flex_none().px_3().py_1().gap_1().items_center()
}

/// "Esquema: appsettings.json (SchemaStore)", with a list to choose another or none.
pub struct SchemaBar {
    support: Entity<DataSupport>,
}

impl SchemaBar {
    pub fn new(support: Entity<DataSupport>, cx: &mut Context<Self>) -> Self {
        cx.observe(&support, |_, _, cx| cx.notify()).detach();
        Self { support }
    }
}

impl Render for SchemaBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let support = self.support.read(cx);
        let label = support.source().map_or_else(|| "Nenhum".to_owned(), |source| source.label());
        let chosen = support.is_chosen();
        let current = support.source().and_then(|source| match source {
            crate::integrations::data::SchemaSource::Embedded(entry) => Some(entry.name),
            crate::integrations::data::SchemaSource::File(..) => None,
        });
        let has_schema = support.source().is_some();
        let weak = self.support.downgrade();
        bar()
            .border_b_1()
            .border_color(cx.theme().border)
            .text_sm()
            .child(div().text_color(cx.theme().muted_foreground).child("Esquema:"))
            .child(
                Button::new("schema-choice")
                    .ghost()
                    .xsmall()
                    .label(label.clone())
                    .accessibility_label(format!("Esquema: {label}"))
                    .dropdown_menu(move |mut menu, _, _| {
                        let choose = |chosen: Option<Option<&'static schemas::Entry>>| {
                            let weak = weak.clone();
                            move |_: &gpui_kit::ClickEvent,
                                  _: &mut Window,
                                  cx: &mut gpui_kit::App| {
                                weak.update(cx, |support, cx| support.choose(chosen, cx)).ok();
                            }
                        };
                        menu = menu.item(
                            PopupMenuItem::new("Pelo arquivo")
                                .checked(!chosen)
                                .on_click(choose(None)),
                        );
                        menu = menu.separator();
                        for entry in schemas::entries() {
                            let item =
                                PopupMenuItem::new(format!("{} ({})", entry.name, entry.source))
                                    .checked(chosen && current == Some(entry.name))
                                    .on_click(choose(Some(Some(entry))));
                            menu = menu.item(item);
                        }
                        menu.separator().item(
                            PopupMenuItem::new("Nenhum")
                                .checked(chosen && !has_schema)
                                .on_click(choose(Some(None))),
                        )
                    }),
            )
    }
}

/// Formatting buttons and "Prévia lado a lado" of a Markdown file.
pub struct MarkdownBar {
    panel: WeakEntity<DocumentPanel>,
}

impl MarkdownBar {
    pub fn new(panel: WeakEntity<DocumentPanel>, _: &mut Context<Self>) -> Self {
        Self { panel }
    }
}

const BUTTONS: [(Format, AppIcon, &str); 6] = [
    (Format::Bold, AppIcon::TextBold, "Negrito (Ctrl+B)"),
    (Format::Italic, AppIcon::TextItalic, "Itálico (Ctrl+I)"),
    (Format::Link, AppIcon::Link, "Link"),
    (Format::Code, AppIcon::Code, "Código"),
    (Format::BulletList, AppIcon::TextBulletList, "Lista"),
    (Format::NumberedList, AppIcon::TextNumberList, "Lista numerada"),
];

impl Render for MarkdownBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self.panel.clone();
        let buttons = BUTTONS.into_iter().enumerate().map(|(ix, (format, icon, tooltip))| {
            let panel = panel.clone();
            let name = tooltip.split(" (").next().unwrap_or(tooltip).to_owned();
            Button::new(("markdown-format", ix))
                .ghost()
                .xsmall()
                .icon(Icon::new(icon))
                .tooltip(tooltip)
                .accessibility_label(name)
                .on_click(move |_, window, cx| {
                    panel.update(cx, |panel, cx| panel.format_markdown(format, window, cx)).ok();
                })
        });
        let preview = self.panel.clone();
        bar()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(buttons)
            .child(div().flex_1())
            .child(
                Button::new("markdown-preview")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(AppIcon::Eye))
                    .label("Prévia lado a lado")
                    .tooltip("Prévia lado a lado (Ctrl+K, V)")
                    .on_click(move |_, _, cx| {
                        preview.update(cx, |_, cx| cx.emit(DocumentEvent::MarkdownPreview)).ok();
                    }),
            )
    }
}
