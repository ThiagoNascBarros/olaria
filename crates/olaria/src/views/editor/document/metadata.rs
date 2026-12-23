//! Tabs of code that is not in the solution (OLARIA-048): the title that says where it came from,
//! the strip above it, and no editing.

use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    component::{ActiveTheme as _, Icon, h_flex},
    div,
};
use olaria_core::language::metadata_source::MetadataSource;

use super::DocumentPanel;
use crate::{assets::AppIcon, theme::editor_background};

impl DocumentPanel {
    /// The code the C# server wrote, which is only for reading.
    pub fn metadata(&self) -> Option<&MetadataSource> {
        self.metadata.as_ref()
    }

    /// `JsonSerializer [descompilado]`.
    pub(in super::super) fn is_metadata(&self) -> bool {
        self.metadata.is_some()
    }

    pub(super) fn metadata_title(&self) -> Option<SharedString> {
        let metadata = self.metadata.as_ref()?;
        let name = self.name();
        Some(format!("{} {}", name.trim_end_matches(".cs"), metadata.tag()).into())
    }

    /// The editor does not take typing here, but Olaria's own commands change it directly.
    pub(super) fn undo_metadata_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.metadata.is_none() || self.text(cx) == self.saved {
            return false;
        }
        let saved = self.saved.to_string();
        self.editor.update(cx, |editor, cx| {
            let cursor = editor.cursor().min(saved.len());
            editor.replace_all(saved, window, cx);
            editor.set_selected_range(cursor..cursor, cx);
        });
        true
    }

    pub(super) fn render_metadata_strip(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let warning = SharedString::from(self.metadata.as_ref()?.warning());
        Some(
            h_flex()
                .id("metadata-strip")
                .aria_label(warning.clone())
                .flex_none()
                .px_3()
                .py_1p5()
                .gap_2()
                .bg(editor_background(cx).blend(cx.theme().warning.opacity(0.16)))
                .border_b_1()
                .border_color(cx.theme().border)
                .child(Icon::new(AppIcon::Info).text_color(cx.theme().warning))
                .child(div().flex_1().min_w_0().child(warning))
                .test_support(),
        )
    }
}
