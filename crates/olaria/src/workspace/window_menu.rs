//! The "Janela" menu: groups, "Nova Janela", "Dividir", tab navigation and the tab options.

use gpui_kit::{App, Context, InteractiveElement, Window};
use olaria_core::{
    config::settings::{CloseButton, TabSettings},
    editing::tab_order::CloseScope,
};

use super::Workspace;
use crate::{
    actions::{
        CloseAllDocuments, MoveToNextGroup, MoveToPreviousGroup, NewHorizontalGroup,
        NewVerticalGroup, NewWindow, NextTab, PreviousTab, PreviousUsedTab, PromotePreview,
        ResetWindowLayout, SetTabOption, SplitDocument, TabOption, TogglePinTab,
    },
    views::editor::TabCommand,
};

impl Workspace {
    /// Runs a tab command on the tab in use.
    fn on_active_tab(&mut self, command: TabCommand, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor().cloned() else { return };
        editor.update(cx, |editor, cx| {
            if let Some(tab) = editor.active_tab() {
                editor.tab_command(tab.id(), command, window, cx);
            }
        });
    }

    pub(super) fn set_tab_option(
        &mut self,
        option: TabOption,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_settings(|settings| change(&mut settings.tabs, option), window, cx);
    }

    /// The handlers of the "Janela" menu, for the editor screen.
    pub(super) fn window_actions<E: InteractiveElement>(root: E, cx: &mut Context<Self>) -> E {
        root.on_action(tab::<NewWindow>(TabCommand::NewWindow, cx))
            .on_action(tab::<SplitDocument>(TabCommand::ToggleSplit, cx))
            .on_action(tab::<NewVerticalGroup>(TabCommand::NewGroup { vertical: true }, cx))
            .on_action(tab::<NewHorizontalGroup>(TabCommand::NewGroup { vertical: false }, cx))
            .on_action(tab::<MoveToNextGroup>(TabCommand::MoveToGroup { next: true }, cx))
            .on_action(tab::<MoveToPreviousGroup>(TabCommand::MoveToGroup { next: false }, cx))
            .on_action(tab::<TogglePinTab>(TabCommand::TogglePin, cx))
            .on_action(tab::<PromotePreview>(TabCommand::Promote, cx))
            .on_action(tab::<CloseAllDocuments>(TabCommand::CloseMany(CloseScope::All), cx))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.cycle_tab(true, window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.cycle_tab(false, window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &PreviousUsedTab, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.previous_used_tab(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ResetWindowLayout, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.reset_window_layout(window, cx));
                }
            }))
            .on_action(cx.listener(|this, action: &SetTabOption, window, cx| {
                this.set_tab_option(action.0, window, cx);
            }))
    }
}

/// A handler that runs `command` on the tab in use.
fn tab<A: 'static>(
    command: TabCommand,
    cx: &mut Context<Workspace>,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    cx.listener(move |this: &mut Workspace, _: &A, window, cx| {
        this.on_active_tab(command, window, cx);
    })
}

fn change(tabs: &mut TabSettings, option: TabOption) {
    match option {
        TabOption::Placement(placement) => tabs.placement = placement,
        TabOption::MultiRow => tabs.multi_row = !tabs.multi_row,
        TabOption::PinnedRow => tabs.pinned_row = !tabs.pinned_row,
        TabOption::ColorByProject => tabs.color_by_project = !tabs.color_by_project,
        TabOption::CloseOnHover => {
            tabs.close_button = match tabs.close_button {
                CloseButton::Always => CloseButton::OnHover,
                CloseButton::OnHover => CloseButton::Always,
            }
        }
        TabOption::InsertLeft => tabs.insert_left = !tabs.insert_left,
        TabOption::Preview => tabs.preview = !tabs.preview,
    }
}
