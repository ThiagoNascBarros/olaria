//! Explorer files and find in files.

use std::path::PathBuf;

use gpui_kit::{AppContext as _, Context, Entity, SharedString, Window};
use olaria_core::{
    config::settings::OpenSource,
    dotnet::solution::list_dir_with,
    editing::{document::Document, editorconfig::EditorStyle},
};

use super::{Workspace, notify_error, run::BuildKind};
use crate::views::{
    editor::{DocumentPanel, EditorView, ExplorerCommand, Target},
    reference_manager::ReferenceTab,
};

/// What to do with a tab once it is open.
pub(super) type AfterOpen =
    Box<dyn FnOnce(&Entity<DocumentPanel>, &mut Window, &mut gpui_kit::App)>;

impl Workspace {
    /// One branch per command of the tree's menu. The empty ones belong to the feature that
    /// implements them, which also turns the command on in `Ready`.
    pub(super) fn on_explorer_command(
        &mut self,
        editor: &Entity<EditorView>,
        command: ExplorerCommand,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            // The same as a double click on the file.
            ExplorerCommand::Open => self.open_file(editor, target.path, None, window, cx),
            ExplorerCommand::NewItem => self.show_new_item(editor, target, window, cx),
            ExplorerCommand::NewFolder => self.new_folder(editor, target, window, cx),
            ExplorerCommand::NewSolutionFolder => {
                self.new_solution_folder(editor, target, window, cx)
            }
            ExplorerCommand::NewProject => self.add_new_project(editor, target, window, cx),
            ExplorerCommand::ExistingProject => {
                self.add_existing_project(editor, target, window, cx)
            }
            ExplorerCommand::Rename => self.rename_item(editor, target, window, cx),
            ExplorerCommand::Delete => self.delete_item(editor, target, window, cx),
            ExplorerCommand::Copy => self.copy_item(editor, target, cx),
            ExplorerCommand::Cut => self.cut_item(editor, target, cx),
            ExplorerCommand::Paste => self.paste_item(editor, target, window, cx),
            ExplorerCommand::CopyFullPath => self.copy_full_path(target, cx),
            ExplorerCommand::ViewHistory => {
                self.show_file_history(editor, target.path, None, window, cx);
            }
            ExplorerCommand::CompareWith => self.compare_with(target.path, window, cx),
            ExplorerCommand::OpenInFileManager => self.open_in_file_manager(target, window, cx),
            ExplorerCommand::OpenInTerminal => self.open_in_terminal(target, window, cx),
            ExplorerCommand::Build => self.build_target(BuildKind::Build, target, window, cx),
            ExplorerCommand::Rebuild => self.build_target(BuildKind::Rebuild, target, window, cx),
            ExplorerCommand::Clean => self.build_target(BuildKind::Clean, target, window, cx),
            ExplorerCommand::Publish => self.publish_target(editor, target, window, cx),
            ExplorerCommand::ManageUserSecrets => {
                self.manage_user_secrets(editor, target, window, cx)
            }
            ExplorerCommand::RestorePackages => self.restore_packages(editor, target, window, cx),
            ExplorerCommand::ManagePackages => self.manage_packages(editor, target, window, cx),
            ExplorerCommand::EditProjectFile => {
                self.open_file(editor, target.path, None, window, cx)
            }
            ExplorerCommand::SetAsStartup => self.set_as_startup(editor, target, cx),
            ExplorerCommand::ConfigureStartup => self.configure_startup(editor, window, cx),
            ExplorerCommand::RemoveFromSolution => {
                self.remove_from_solution(editor, target, window, cx)
            }
            ExplorerCommand::RenameSolution => {
                self.rename_solution_item(editor, target, window, cx)
            }
            ExplorerCommand::Properties => self.show_project_properties(editor, target, window, cx),
            ExplorerCommand::AddProjectReference => {
                self.show_reference_manager(editor, target, ReferenceTab::Projects, window, cx)
            }
            ExplorerCommand::AddAssemblyReference => {
                self.show_reference_manager(editor, target, ReferenceTab::Browse, window, cx)
            }
            ExplorerCommand::UpdatePackage => self.manage_packages(editor, target, window, cx),
            ExplorerCommand::UpdateAllPackages => {
                self.update_all_packages(editor, target, window, cx)
            }
            ExplorerCommand::RemoveReference => self.remove_reference(editor, target, window, cx),
            ExplorerCommand::OpenOnNuget => self.open_on_nuget(target, cx),
            ExplorerCommand::InstallAsDirect => self.install_as_direct(editor, target, window, cx),
            ExplorerCommand::UnloadProject => {
                self.change_unloaded(editor, |set| _ = set.insert(target.path.clone()), cx)
            }
            ExplorerCommand::ReloadProject => {
                self.change_unloaded(editor, |set| _ = set.remove(&target.path), cx)
            }
            ExplorerCommand::UnloadOthers => self.unload_unrelated(editor, target, cx),
            ExplorerCommand::SaveAsFilter => self.save_as_filter(editor, window, cx),
            ExplorerCommand::ManageSolutionPackages => self.show_solution_packages(window, cx),
            ExplorerCommand::ConvertToCentral => self.convert_to_central(window, cx),
            ExplorerCommand::CleanUp => self.clean_target(editor, target, window, cx),
            ExplorerCommand::NewEditorConfig => self.new_editorconfig(editor, target, window, cx),
            ExplorerCommand::AddDockerSupport => {
                self.add_docker_support(editor, target.path, false, window, cx)
            }
            ExplorerCommand::AddOrchestratorSupport => {
                self.add_docker_support(editor, target.path, true, window, cx)
            }
            ExplorerCommand::ShowUnloaded | ExplorerCommand::HideUnloaded => {
                self.schedule_session_save(cx)
            }
            // The tree selects the project and changes its own root.
            ExplorerCommand::GoToProject | ExplorerCommand::ScopeToThis => {}
        }
    }

    pub(super) fn load_dir(
        &mut self,
        editor: &Entity<EditorView>,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        // Whatever made the tree read a folder again may have changed the files the search knows.
        self.tree_search.forget_files();
        let show_all = editor.read(cx).explorer().read(cx).show_all();
        let editor = editor.downgrade();
        let listing = cx.background_spawn({
            let path = path.clone();
            async move { list_dir_with(&path, show_all) }
        });
        cx.spawn(async move |_, cx| {
            let entries = listing.await.map_err(|error| SharedString::from(error.to_string()));
            editor.update(cx, |editor, cx| editor.set_dir(path, entries, cx)).ok();
        })
        .detach();
    }

    pub(super) fn open_file(
        &mut self,
        editor: &Entity<EditorView>,
        path: PathBuf,
        position: Option<(u32, u32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_file_as(editor, path, position, false, None, window, cx);
    }

    /// Like [`Workspace::open_file`], then runs `after` on the tab, open or opened.
    pub(super) fn open_file_then(
        &mut self,
        editor: &Entity<EditorView>,
        path: PathBuf,
        position: Option<(u32, u32)>,
        after: Option<AfterOpen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_file_as(editor, path, position, false, after, window, cx);
    }

    /// Opens a file from a single click or a search: in the preview tab, if the options say so.
    pub(super) fn preview_file(
        &mut self,
        editor: &Entity<EditorView>,
        path: PathBuf,
        position: Option<(u32, u32)>,
        source: OpenSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preview = self.settings.tabs.previews(source);
        self.open_file_as(editor, path, position, preview, None, window, cx);
    }

    /// Opens a file, or brings its tab to the front. `preview` opens it in the preview tab; an
    /// already open preview opened again without it becomes a normal tab. Then runs `after` on
    /// the tab.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn open_file_as(
        &mut self,
        editor: &Entity<EditorView>,
        path: PathBuf,
        position: Option<(u32, u32)>,
        preview: bool,
        after: Option<AfterOpen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Its designer, unless someone wants a place in the text.
        if position.is_none()
            && after.is_none()
            && (self.show_editorconfig(editor, &path, window, cx)
                || self.show_report(editor, &path, window, cx))
        {
            return;
        }
        let after = std::cell::Cell::new(after);
        let editor = editor.downgrade();
        let opening = cx.background_spawn({
            let path = path.clone();
            async move { (Document::open(&path), EditorStyle::for_file(&path)) }
        });
        cx.spawn_in(window, async move |this, cx| {
            // An already open file is just brought to the front, with the text being edited.
            let activate = |editor: &mut EditorView, window: &mut Window, cx: &mut Context<_>| {
                let Some(panel) = editor.find(&path, cx) else { return false };
                match preview {
                    // A click on the file in the tree shows it, but the focus stays in the tree.
                    true => editor.show(&panel, window, cx),
                    false => {
                        editor.promote(&panel, cx);
                        editor.activate(&panel, window, cx);
                    }
                }
                if let Some(position) = position {
                    panel.update(cx, |panel, cx| panel.go_to(position, window, cx));
                }
                if let Some(after) = after.take() {
                    after(&panel, window, cx);
                }
                true
            };
            if editor.update_in(cx, activate).unwrap_or(true) {
                return;
            }
            let (opened, style) = opening.await;
            let added = editor.update_in(cx, |editor, window, cx| match opened {
                // Another double click may have opened the same file during the read.
                Ok(_) if activate(editor, window, cx) => None,
                Ok((document, text)) => {
                    let panel = editor.add_document(document, text, style, preview, window, cx);
                    if let Some(position) = position {
                        panel.update(cx, |panel, cx| panel.go_to(position, window, cx));
                    }
                    if let Some(after) = after.take() {
                        after(&panel, window, cx);
                    }
                    Some(panel)
                }
                Err(error) => {
                    notify_error(error.to_string(), window, cx);
                    None
                }
            });
            if let Ok(Some(panel)) = added {
                this.update(cx, |this, cx| this.attach_language(&panel, cx)).ok();
            }
        })
        .detach();
    }
}
