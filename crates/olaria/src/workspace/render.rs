//! Window drawing: title bar, docks and the current screen.

use gpui_kit::{
    Context, Div, InteractiveElement as _, IntoElement, MouseButton, NavigationDirection,
    ParentElement as _, Render, SharedString, Stateful, Styled as _, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _, StyledExt as _, TitleBar,
        button::{Button, ButtonVariants as _},
        dock::DockPlacement,
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::config::settings::{AutoSave, ThemeChoice};

use super::{Screen, Workspace, run::BuildKind};
use crate::{
    actions::{
        Build, Clean, CloneRepository, CloseDocument, CloseSolution, ConfigurationManager,
        DecreaseScale, ExplorerFilterOpen, ExplorerFilterPending, ExplorerSearch,
        ExplorerSyncActive, FindInFiles, FindReferences, FormatDocument, GitFetch, GitPull,
        GitPush, GitSync, GoToFile, IncreaseScale, ManagePackages, ManageSolutionPackages,
        NewProject, NewTerminal, OpenFolder, OpenProject, Quit, Rebuild, RenameSymbol,
        ReplaceInFiles, ResetScale, RunOutside, RunTests, Save, SaveAll, SendRequest, SetAppScale,
        SetAutoSave, SetEditorZoom, SetMapWidth, SetScrollbarMode, SetShowWhitespace, ShowAccounts,
        ShowGit, ShowGitRepository, ShowGitSettings, ShowProblems, ShowPullRequests, ShowTests,
        ToggleBracketColors, ToggleBracketMatch, ToggleColumnGuide, ToggleDefaultWordWrap,
        ToggleExplorer, ToggleMapPreview, ToggleOutput, ToggleReferenceHighlight,
        ToggleScrollbarBreakpoints, ToggleScrollbarChanges, ToggleScrollbarCursor,
        ToggleScrollbarMarks, ToggleTrackActive, ToggleTrailingWhitespace, ToggleWhitespace,
        ToggleWrapGlyphs, UndoReplaceInFiles, UseDarkTheme, UseLightTheme, UseSystemTheme,
        ZoomEditorIn, ZoomEditorOut,
    },
    assets::AppIcon,
    theme::ui,
    views::{
        editor::{DocumentTab, Only},
        logo,
        pull_requests::PullsPage,
    },
};

impl Workspace {
    pub(super) fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let is_dark = cx.theme().is_dark();
        let (icon, label, next) = match is_dark {
            true => (AppIcon::Sun, "Mudar para o tema claro", ThemeChoice::Light),
            false => (AppIcon::Moon, "Mudar para o tema escuro", ThemeChoice::Dark),
        };
        let solution = self
            .editor()
            .filter(|_| self.screen == Screen::Editor)
            .map(|editor| SharedString::from(editor.read(cx).solution().name.clone()));
        TitleBar::new()
            .on_close_window(cx.listener(|this, _, window, cx| this.request_close(window, cx)))
            .child(h_flex().gap_2().child(logo(18., cx)).child(self.menu_bar.clone()).when_some(
                solution,
                |bar, name| {
                    bar.child(
                        div()
                            .flex_none()
                            .max_w(ui(280.))
                            .truncate()
                            .px_2()
                            .rounded(cx.theme().radius)
                            .bg(cx.theme().muted)
                            .text_sm()
                            .font_semibold()
                            .child(name),
                    )
                },
            ))
            .child(
                h_flex()
                    .px_2()
                    // Without this, clicking the buttons starts dragging the window.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new("toggle-theme")
                            .ghost()
                            .small()
                            .icon(Icon::new(icon))
                            .tooltip(label)
                            .accessibility_label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_theme(next, window, cx);
                            })),
                    ),
            )
    }

    pub(super) fn toggle_dock(
        &self,
        placement: DockPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.editor().cloned() {
            editor.update(cx, |editor, cx| editor.toggle_dock(placement, window, cx));
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.screen {
            Screen::Start => self.start.clone().into_any_element(),
            Screen::NewProject => {
                div().size_full().children(self.new_project().cloned()).into_any_element()
            }
            Screen::Editor => div().size_full().children(self.editor().cloned()).into_any_element(),
        };
        v_flex()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(ui(13.))
            .on_action(cx.listener(|this, _: &NewProject, window, cx| {
                this.show_new_project(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenProject, window, cx| {
                this.pick_and_open(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloneRepository, window, cx| {
                this.show_clone(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFolder, window, cx| {
                this.pick_and_open(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.request_close(window, cx)))
            .on_action(cx.listener(|this, _: &UseSystemTheme, window, cx| {
                this.set_theme(ThemeChoice::System, window, cx);
            }))
            .on_action(cx.listener(|this, _: &UseLightTheme, window, cx| {
                this.set_theme(ThemeChoice::Light, window, cx);
            }))
            .on_action(cx.listener(|this, _: &UseDarkTheme, window, cx| {
                this.set_theme(ThemeChoice::Dark, window, cx);
            }))
            .on_action(cx.listener(|this, action: &SetAppScale, window, cx| {
                this.change_settings(|settings| settings.app_scale = action.0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &IncreaseScale, window, cx| {
                this.step_scale(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DecreaseScale, window, cx| {
                this.step_scale(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetScale, window, cx| {
                this.change_settings(|settings| settings.app_scale = 100, window, cx);
            }))
            .on_action(cx.listener(|this, action: &SetEditorZoom, window, cx| {
                this.change_settings(|settings| settings.editor_zoom = action.0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomEditorIn, window, cx| {
                this.step_zoom(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomEditorOut, window, cx| {
                this.step_zoom(false, window, cx);
            }))
            .on_action(cx.listener(|this, action: &SetAutoSave, window, cx| {
                this.set_auto_save(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleWhitespace, window, cx| {
                this.toggle_editor_option(|o| &mut o.show_whitespace, window, cx);
            }))
            .on_action(cx.listener(|this, action: &SetShowWhitespace, window, cx| {
                let show = action.0;
                this.change_settings(|s| s.editor.all.show_whitespace = show, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleDefaultWordWrap, window, cx| {
                this.toggle_editor_option(|o| &mut o.word_wrap, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleWrapGlyphs, window, cx| {
                this.toggle_editor_option(|o| &mut o.wrap_glyphs, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTrailingWhitespace, window, cx| {
                this.toggle_editor_option(|o| &mut o.highlight_trailing_whitespace, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::actions::ToggleStickyScroll, window, cx| {
                this.toggle_editor_option(|o| &mut o.sticky_scroll, window, cx);
            }))
            .on_action(cx.listener(
                |this, _: &crate::actions::ToggleCollapseRegionsOnOpen, window, cx| {
                    this.toggle_editor_option(|o| &mut o.collapse_regions_on_open, window, cx);
                },
            ))
            .on_action(cx.listener(
                |this, _: &crate::actions::ToggleCollapseUsingsOnOpen, window, cx| {
                    this.toggle_editor_option(|o| &mut o.collapse_usings_on_open, window, cx);
                },
            ))
            .on_action(cx.listener(|this, _: &ToggleBracketColors, window, cx| {
                this.toggle_editor_option(|o| &mut o.bracket_colors, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleBracketMatch, window, cx| {
                this.toggle_editor_option(|o| &mut o.bracket_match, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleReferenceHighlight, window, cx| {
                this.toggle_editor_option(|o| &mut o.highlight_references, window, cx);
            }))
            .on_action(cx.listener(|this, action: &SetScrollbarMode, window, cx| {
                let mode = action.0;
                this.change_settings(|s| s.editor.all.scrollbar.mode = mode, window, cx);
            }))
            .on_action(cx.listener(|this, action: &SetMapWidth, window, cx| {
                let width = action.0;
                this.change_settings(|s| s.editor.all.scrollbar.map_width = width, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleMapPreview, window, cx| {
                this.toggle_editor_option(|o| &mut o.scrollbar.map_preview, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleScrollbarChanges, window, cx| {
                this.toggle_editor_option(|o| &mut o.scrollbar.show_changes, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleScrollbarMarks, window, cx| {
                this.toggle_editor_option(|o| &mut o.scrollbar.show_marks, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleScrollbarBreakpoints, window, cx| {
                this.toggle_editor_option(|o| &mut o.scrollbar.show_breakpoints, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleScrollbarCursor, window, cx| {
                this.toggle_editor_option(|o| &mut o.scrollbar.show_cursor, window, cx);
            }))
            .on_action(cx.listener(|this, action: &ToggleColumnGuide, window, cx| {
                let column = action.0;
                this.change_settings(|s| s.editor.toggle_guide(column), window, cx);
            }))
            .when(self.screen == Screen::Editor, |root| {
                Self::compare_actions(
                    Self::mark_actions(
                        Self::editor_actions(
                            Self::definition_actions(
                                Self::api_actions(
                                    Self::language_option_actions(
                                        Self::file_history_actions(
                                            Self::cleanup_actions(
                                                Self::window_actions(root, cx),
                                                cx,
                                            ),
                                            cx,
                                        ),
                                        cx,
                                    ),
                                    cx,
                                ),
                                cx,
                            ),
                            cx,
                        ),
                        cx,
                    ),
                    cx,
                )
                // The mouse's side buttons, as in Visual Studio and the browsers.
                .on_mouse_down(
                    MouseButton::Navigate(NavigationDirection::Back),
                    cx.listener(|this, _, window, cx| this.navigate(-1, window, cx)),
                )
                .on_mouse_down(
                    MouseButton::Navigate(NavigationDirection::Forward),
                    cx.listener(|this, _, window, cx| this.navigate(1, window, cx)),
                )
            })
            .child(self.render_title_bar(cx))
            .child(div().flex_1().min_h_0().child(content))
            .children(self.go_to_all.as_ref().map(|open| open.view.clone()))
            .children(self.go_to_line.as_ref().map(|open| open.view.clone()))
    }
}

impl Workspace {
    /// Actions that only make sense with a solution or folder open.
    fn editor_actions(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let root = Self::debugger_actions(root, cx);
        let root = Self::build_actions(root, cx);
        let root = Self::test_actions(root, cx);
        let root = Self::endpoints_actions(root, cx);
        let root = Self::containers_actions(root, cx);
        Self::diagnostics_actions(root, cx)
            .on_action(cx.listener(|this, action: &RunOutside, _, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.set_outside(action.0, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &Save, window, cx| {
                let active = this.editor().and_then(|editor| editor.read(cx).active().cloned());
                // In a peek, its file.
                let active =
                    active.map(|active| active.read(cx).peeked_tab(window, cx).unwrap_or(active));
                // With autosave on, Ctrl+S still applies `.editorconfig`.
                let is_automatic = this.settings.auto_save != AutoSave::Off;
                let dirty = active.filter(|a| is_automatic || a.read(cx).is_dirty());
                this.save_all(dirty.into_iter().collect(), window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveAll, window, cx| {
                this.save_all(this.dirty(cx), window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseDocument, window, cx| {
                // Closes the tab in use, even a pinned one, as Ctrl+F4 does in VS.
                let Some(editor) = this.editor().cloned() else { return };
                match editor.read(cx).active_tab() {
                    Some(DocumentTab::View(view)) => editor.update(cx, |editor, cx| {
                        editor.remove_view(&view, window, cx);
                    }),
                    Some(DocumentTab::Document(active)) => this.close_document(active, window, cx),
                    None => {
                        let active = editor.read(cx).active().cloned();
                        if let Some(active) = active {
                            this.close_document(active, window, cx);
                        }
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &CloseSolution, window, cx| {
                this.close_solution(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindInFiles, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.show_find(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ReplaceInFiles, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.show_replace(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &UndoReplaceInFiles, window, cx| {
                this.undo_replace(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowProblems, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.show_problems(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &Build, window, cx| {
                this.build_solution(BuildKind::Build, window, cx);
            }))
            .on_action(|_: &crate::actions::OpenSnippetManager, window, cx| {
                crate::views::editor::snippet_manager::open(window, cx);
            })
            .on_action(cx.listener(|this, _: &ConfigurationManager, window, cx| {
                this.show_config_manager(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Rebuild, window, cx| {
                this.build_solution(BuildKind::Rebuild, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Clean, window, cx| {
                this.build_solution(BuildKind::Clean, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SendRequest, window, cx| {
                this.send_request_at_cursor(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RunTests, window, cx| {
                this.run_all_tests(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::actions::RunFailedTests, window, cx| {
                this.run_failed_tests(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::actions::RunLastTests, window, cx| {
                this.run_last_tests(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowGit, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.show_git(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ShowGitRepository, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.show_git_repository(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ShowGitSettings, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.show_git_settings(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ShowPullRequests, window, cx| {
                this.show_pulls(PullsPage::List, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowAccounts, window, cx| {
                this.show_pulls(PullsPage::Account, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GitFetch, window, cx| this.fetch(window, cx)))
            .on_action(cx.listener(|this, _: &GitPull, window, cx| this.pull(window, cx)))
            .on_action(cx.listener(|this, _: &GitPush, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    this.push(&editor, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GitSync, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    this.sync(&editor, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowTests, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.show_tests(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &NewTerminal, window, cx| {
                this.open_shell(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ManagePackages, window, cx| {
                this.show_packages(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ManageSolutionPackages, window, cx| {
                this.show_solution_packages(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RenameSymbol, window, cx| {
                this.rename_symbol(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindReferences, window, cx| {
                this.find_references(window, cx);
            }))
            .on_action(cx.listener(|_, chord: &crate::actions::MenuChord, window, cx| {
                window.dispatch_action(chord.0.action(), cx);
            }))
            // Outside the code editor (one-line fields), Cut and Paste are the kit's own.
            .on_action(cx.listener(|_, _: &crate::actions::CutSelectionOrLine, window, cx| {
                window.dispatch_action(Box::new(gpui_kit::component::input::Cut), cx);
            }))
            .on_action(cx.listener(|_, _: &crate::actions::PasteSelectionOrLines, window, cx| {
                window.dispatch_action(Box::new(gpui_kit::component::input::Paste), cx);
            }))
            .on_action(cx.listener(|this, _: &FormatDocument, window, cx| {
                this.format_document(window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToFile, window, cx| {
                this.show_go_to_all(Some(olaria_core::navigation::Filter::Files), window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::actions::GoToAll, window, cx| {
                this.show_go_to_all(None, window, cx);
            }))
            .on_action(cx.listener(|this, action: &crate::actions::GoToFiltered, window, cx| {
                this.show_go_to_all(Some(action.0), window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::actions::GoToLine, window, cx| {
                this.show_go_to_line(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::actions::NavigateBackward, window, cx| {
                this.navigate(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::actions::NavigateForward, window, cx| {
                this.navigate(1, window, cx);
            }))
            .on_action(cx.listener(|this, action: &crate::actions::NavigateSteps, window, cx| {
                this.navigate(action.0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ExplorerSearch, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.search_explorer(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ExplorerSyncActive, _, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| editor.sync_explorer(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ExplorerFilterPending, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| {
                        editor.toggle_explorer_filter(Only::Pending, window, cx);
                    });
                }
            }))
            .on_action(cx.listener(|this, _: &ExplorerFilterOpen, window, cx| {
                if let Some(editor) = this.editor().cloned() {
                    editor.update(cx, |editor, cx| {
                        editor.toggle_explorer_filter(Only::Open, window, cx);
                    });
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleTrackActive, window, cx| {
                let track = !this.settings.track_active;
                this.change_settings(|settings| settings.track_active = track, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleExplorer, window, cx| {
                this.toggle_dock(DockPlacement::Right, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleOutput, window, cx| {
                this.toggle_dock(DockPlacement::Bottom, window, cx);
            }))
    }
}
