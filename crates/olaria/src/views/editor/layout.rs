//! Editor drawing: toolbar, zoom and status bar.

use gpui_kit::{
    Action, Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Redo, Undo},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::config::settings::AutoSave;

use super::EditorView;
use crate::{
    actions::{
        CleanupOnSave, ConfigureCleanup, NavigateBackward, NavigateForward, NavigateSteps,
        RunCleanup, Save, SaveAll, SetEditorZoom, UndoReplaceInFiles, UseCleanupProfile,
    },
    assets::AppIcon,
    theme::{EDITOR_ZOOMS, accents, ui},
    views::branch_picker::{PickerPlace, branch_popover},
};

impl EditorView {
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let run = self.render_run_controls(cx);
        let navigation = self.render_navigation(cx);
        let colors = accents(cx);
        let has_document = self.active.is_some();
        let is_dirty = self.active.as_ref().is_some_and(|active| active.read(cx).is_dirty());
        let any_dirty = !self.dirty(cx).is_empty();
        let button = |id: &'static str, icon: Icon, label: &'static str, action: &dyn Action| {
            let action = action.boxed_clone();
            Button::new(id)
                .ghost()
                .small()
                .icon(icon)
                .tooltip(label)
                .accessibility_label(label)
                .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
        };
        // Undo and redo act on whatever has focus, which clicking the button would have taken away.
        let edit = |id: &'static str, icon: AppIcon, label: &'static str, action: &dyn Action| {
            let (action, active) = (action.boxed_clone(), self.active.clone());
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::new(icon))
                .tooltip(label)
                .accessibility_label(label)
                .disabled(!has_document)
                .on_click(move |_, window, cx| {
                    if let Some(active) = &active {
                        active.update(cx, |active, cx| active.focus(window, cx));
                        window.dispatch_action(action.boxed_clone(), cx);
                    }
                })
        };
        let separator = || div().w(px(1.)).h(ui(18.)).mx_1().bg(cx.theme().border);
        h_flex()
            .px_2()
            .pb_1()
            .gap_0p5()
            .child(
                button(
                    "tool-save",
                    Icon::new(AppIcon::Save).when(is_dirty, |icon| icon.text_color(colors.blue)),
                    "Salvar (Ctrl+S)",
                    &Save,
                )
                .disabled(!is_dirty),
            )
            .child(
                button(
                    "tool-save-all",
                    Icon::new(AppIcon::SaveAll)
                        .when(any_dirty, |icon| icon.text_color(colors.blue)),
                    "Salvar tudo (Ctrl+Shift+S)",
                    &SaveAll,
                )
                .disabled(!any_dirty),
            )
            .child(separator())
            .child(edit("tool-undo", AppIcon::Undo, "Desfazer (Ctrl+Z)", &Undo))
            .child(edit("tool-redo", AppIcon::Redo, "Refazer (Ctrl+Y)", &Redo))
            .child(separator())
            .children(navigation)
            .child(separator())
            .child(run)
    }

    /// "Navegar para trás" and "para frente", each with the list of its places, as in Visual
    /// Studio's standard toolbar.
    fn render_navigation(&self, cx: &mut Context<Self>) -> [impl IntoElement + use<>; 2] {
        let (back, forward) = self.navigation.clone();
        let muted = cx.theme().muted_foreground;
        let side = |id: &'static str,
                    icon: AppIcon,
                    label: &'static str,
                    action: Box<dyn Action>,
                    places: Vec<SharedString>,
                    sign: i32| {
            let list_label = format!("Lista de {}", label.split(" (").next().unwrap_or(label));
            h_flex()
                .child(
                    Button::new(id)
                        .ghost()
                        .small()
                        .icon(Icon::new(icon))
                        .tooltip(label)
                        .accessibility_label(label)
                        .disabled(places.is_empty())
                        .on_click(move |_, window, cx| {
                            window.dispatch_action(action.boxed_clone(), cx);
                        }),
                )
                .child(
                    Button::new(SharedString::from(format!("{id}-list")))
                        .ghost()
                        .xsmall()
                        .icon(
                            Icon::new(gpui_kit::component::IconName::ChevronDown)
                                .xsmall()
                                .text_color(muted),
                        )
                        .accessibility_label(list_label)
                        .disabled(places.is_empty())
                        .dropdown_menu(move |mut menu, _, _| {
                            for (index, place) in places.iter().enumerate() {
                                let steps = sign * (index as i32 + 1);
                                let item = PopupMenuItem::new(place.clone())
                                    .action(Box::new(NavigateSteps(steps)));
                                menu = menu.item(item);
                            }
                            menu
                        }),
                )
        };
        [
            side(
                "tool-back",
                AppIcon::ArrowLeft,
                "Navegar para trás (Alt+←)",
                Box::new(NavigateBackward),
                back,
                -1,
            ),
            side(
                "tool-forward",
                AppIcon::ArrowRight,
                "Navegar para frente (Alt+→)",
                Box::new(NavigateForward),
                forward,
                1,
            ),
        ]
    }

    pub(super) fn render_zoom(&self) -> impl IntoElement + use<> {
        let current = self.settings.editor_zoom;
        Button::new("editor-zoom")
            .xsmall()
            .ghost()
            .label(format!("{current}%"))
            .tooltip("Zoom do editor (Ctrl+roda do mouse)")
            .accessibility_label(format!("Mudar o zoom do editor, em {current}%"))
            .dropdown_menu(move |mut menu, _, _| {
                for value in EDITOR_ZOOMS {
                    let item = PopupMenuItem::new(format!("{value}%"))
                        .checked(value == current)
                        .action(Box::new(SetEditorZoom(value)));
                    menu = menu.item(item);
                }
                menu
            })
    }

    /// The broom, as at the bottom of the editor in Visual Studio.
    fn render_cleanup(&self) -> impl IntoElement + use<> {
        let options = self.settings.language.cleanup.clone();
        let active = options.active.min(1);
        Button::new("limpeza")
            .xsmall()
            .ghost()
            .icon(Icon::new(AppIcon::Broom).xsmall())
            .tooltip("Limpeza de Código (Ctrl+K, Ctrl+E)")
            .accessibility_label("Limpeza de Código")
            .dropdown_menu(move |mut menu, _, _| {
                let run = format!("Executar Limpeza de Código (Perfil {})", active + 1);
                menu = menu.item(PopupMenuItem::new(run).action(Box::new(RunCleanup))).separator();
                for index in [0, 1] {
                    let item = PopupMenuItem::new(format!("Usar o Perfil {}", index + 1))
                        .checked(index == active)
                        .action(Box::new(UseCleanupProfile(index)));
                    menu = menu.item(item);
                }
                menu.separator()
                    .item(
                        PopupMenuItem::new("Executar o Perfil 1 ao salvar")
                            .checked(options.on_save)
                            .action(Box::new(CleanupOnSave)),
                    )
                    .item(
                        PopupMenuItem::new("Configurar Limpeza de Código...")
                            .action(Box::new(ConfigureCleanup)),
                    )
            })
    }

    fn render_replace_undo(&self) -> Option<impl IntoElement + use<>> {
        let undo = self.replace_undo.clone()?;
        Some(
            h_flex().gap_2().child(undo).child(
                Button::new("status-undo-replace")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(AppIcon::Undo).xsmall())
                    .label("Desfazer")
                    .tooltip("Desfazer substituição em arquivos")
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(UndoReplaceInFiles), cx);
                    }),
            ),
        )
    }

    /// "Removido X. Desfazer", after removing a dependency.
    pub fn set_undo(&mut self, undo: Option<SharedString>, cx: &mut Context<Self>) {
        self.undo = undo;
        cx.notify();
    }

    pub fn undo_note(&self) -> Option<&SharedString> {
        self.undo.as_ref()
    }

    fn render_undo(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let note = self.undo.clone()?;
        let undo = Button::new("desfazer")
            .link()
            .xsmall()
            .label("Desfazer")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(super::EditorEvent::UndoReference)));
        Some(h_flex().gap_1().child(note).child(undo).into_any_element())
    }

    pub(super) fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let undo = self.render_undo(cx);
        let bar = h_flex()
            .h(ui(26.))
            .px_3()
            .gap_4()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .children(self.render_replace_undo())
            .children(self.render_reset_undo(cx))
            .children(undo);
        let language = self.language.clone();
        let sdk = self.render_sdk(cx);
        let branch = self.git.read(cx).status().map(|status| {
            let name = status.branch.clone().unwrap_or_else(|| "sem branch".into());
            let label = [("↑", status.ahead), ("↓", status.behind)]
                .into_iter()
                .filter(|(_, count)| *count > 0)
                .fold(name, |name, (arrow, count)| format!("{name} {arrow}{count}"));
            let button = Button::new("status-branch")
                .ghost()
                .xsmall()
                .icon(Icon::new(AppIcon::Branch))
                .label(label)
                .accessibility_label("Branch atual")
                .tooltip("Branches");
            branch_popover(self.git.read(cx).picker(), PickerPlace::StatusBar, button, cx)
        });
        let Some(active) = self.active.as_ref().map(|active| active.read(cx)) else {
            return bar
                .child(match (self.busy, &self.note) {
                    (Some(busy), _) => SharedString::from(busy),
                    (None, Some(note)) => note.clone(),
                    (None, None) => "Pronto".into(),
                })
                .child(div().flex_1())
                .children(branch)
                .children(sdk)
                .child(language);
        };
        let (line, column) = active.cursor(cx);
        let document = active.document();
        let is_csharp = document.path().extension().is_some_and(|it| it == "cs");
        let cleanup = (is_csharp && active.metadata().is_none()).then(|| self.render_cleanup());
        // Until autosave kicks in, "unsaved" would only alarm the user.
        let is_safe = !active.is_dirty() || self.settings.auto_save == AutoSave::AfterDelay;
        let idle: SharedString = if active.problem().is_some() {
            "Salvamento automático em pausa".into()
        } else if self.running && self.debugger.read(cx).stopped().is_some() {
            "Parado".into()
        } else if self.running_outside {
            "Em execução no terminal do Linux".into()
        } else if self.running {
            "Em execução".into()
        } else if !is_safe {
            "Alterações não salvas".into()
        } else {
            match active.saved_at() {
                Some(time) => format!("Salvo às {}", time.strftime("%H:%M")).into(),
                None => "Pronto".into(),
            }
        };
        let idle = self.note.clone().unwrap_or(idle);
        let idle = self.busy.map_or(idle, SharedString::from);
        bar.child(idle)
            .child(div().flex_1())
            .children(branch)
            .children(sdk)
            .child(language)
            .children(cleanup)
            .child(format!("Ln {line}, Col {column}"))
            .child(self.render_zoom())
            .child(document.line_ending().label())
            .child(document.encoding().label())
    }
}

impl Render for EditorView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .child(self.render_toolbar(cx))
            .children(self.render_debug_location(cx))
            .children(self.render_hot_notice(cx))
            .child(div().flex_1().min_h_0().px_2().child(self.dock.clone()))
            .child(self.render_status(cx))
    }
}
