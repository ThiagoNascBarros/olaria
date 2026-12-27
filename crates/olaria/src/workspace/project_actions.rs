//! Commands of the solution and project nodes: build, packages, paths, folders and renaming the
//! solution.

use std::{
    cell::RefCell,
    collections::HashSet,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{AppContext as _, ClipboardItem, Context, Entity, Window};
use olaria_core::{
    dotnet::{
        DotnetError,
        commands::{BuildKind, restore_args},
        solution::Solution,
        solution_edit::rename_solution,
    },
    files::{child_names, validate_file_name},
    support::desktop::file_manager_command,
};

use super::{Workspace, notify_error, run::DotnetCommand};
use crate::{
    dialogs::Validate,
    views::editor::{
        EditorView, NamePlace, NameRequest, OnName, Target, TargetKind, TerminalCommand,
    },
};

const NO_FILE_MANAGER: &str =
    "Não foi possível abrir a pasta: instale o gio (GLib) ou o xdg-open (xdg-utils).";

impl Workspace {
    /// "Compilar", "Recompilar" and "Limpar": the whole solution, or only the project clicked.
    pub(super) fn build_target(
        &mut self,
        kind: BuildKind,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target.kind != TargetKind::Project {
            return self.build_solution(kind, window, cx);
        }
        if let Some(building) = self.build(kind, target.path, window, cx) {
            self.run.task = Some(cx.background_spawn(async move {
                building.await;
            }));
        }
    }

    /// "Restaurar pacotes NuGet": the output goes live to "Saída", and the result to the status
    /// bar.
    pub(super) fn restore_packages(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = target.path.parent().unwrap_or(&target.path).to_path_buf();
        let command = DotnetCommand { arguments: restore_args(&target.path), folder };
        let Some(restoring) = self.execute(
            "Restaurando pacotes...",
            crate::views::editor::OutputSource::Packages,
            vec![command],
            false,
            window,
            cx,
        ) else {
            return;
        };
        let editor = editor.downgrade();
        self.run.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = restoring.await;
            let note = match &result {
                Ok(()) => "Pacotes restaurados",
                Err(DotnetError::Cancelled) => "Restauração interrompida",
                Err(_) => "Falha ao restaurar os pacotes",
            };
            editor.update(cx, |editor, cx| editor.set_note(note, cx)).ok();
            if result.is_ok() {
                this.update(cx, |this, cx| this.refresh_dependencies(cx)).ok();
            }
            if let Err(error) = result
                && !matches!(error, DotnetError::Cancelled)
            {
                this.update_in(cx, |this, window, cx| {
                    this.report_build_failure(&error, window, cx);
                })
                .ok();
            }
        }));
    }

    /// "Gerenciar pacotes NuGet": the packages panel, on the project clicked.
    pub(super) fn manage_packages(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dotnet = self.dotnet.clone();
        let project = match target.kind {
            TargetKind::Project => Some(target.path),
            kind if kind.is_dependency() => target.project,
            _ => None,
        };
        // "Atualizar..." of a package: the installed packages, where the updates are.
        let installed = target.kind == TargetKind::Package;
        editor.update(cx, |editor, cx| {
            editor.show_packages(dotnet, project.as_deref(), window, cx);
            if installed {
                editor.show_installed_packages(cx);
            }
        });
    }

    pub(super) fn copy_full_path(&mut self, target: Target, cx: &mut Context<Self>) {
        let path = target.path.to_string_lossy().into_owned();
        cx.write_to_clipboard(ClipboardItem::new_string(path));
    }

    /// "Abrir pasta no gerenciador de arquivos", with `gio` or `xdg-open`.
    pub(super) fn open_in_file_manager(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search_path = std::env::var_os("PATH");
        let Some(launch) = file_manager_command(&target.path, search_path.as_deref()) else {
            return notify_error(NO_FILE_MANAGER, window, cx);
        };
        let started = std::process::Command::new(&launch.program).args(&launch.arguments).spawn();
        match started {
            // Waits on a thread of its own, so the process does not linger as a zombie.
            Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
            Err(error) => notify_error(format!("{NO_FILE_MANAGER} ({error})"), window, cx),
        }
    }

    /// "Abrir no terminal": a terminal in the folder of the node.
    pub(super) fn open_in_terminal(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = match target.path.is_dir() {
            true => target.path,
            false => target.path.parent().map(Path::to_path_buf).unwrap_or(target.path),
        };
        let title = folder.file_name().map(|name| name.to_string_lossy().into_owned());
        let title = title.unwrap_or_else(|| "Terminal".into()).into();
        let command = TerminalCommand { title, folder, ..Default::default() };
        self.open_terminal(command, window, cx);
    }

    /// "Renomear" on the solution: the name is typed in the tree, as for files. The tabs stay
    /// open, and the session and the recent entry follow the new name.
    pub(super) fn rename_solution_item(
        &mut self,
        editor: &Entity<EditorView>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let file = target.path.clone();
        let is_solution = file.extension().is_some_and(|ext| ext == "sln" || ext == "slnx");
        if !is_solution || !file.is_file() {
            return;
        }
        let old_name = file.file_stem().map(|stem| stem.to_string_lossy().into_owned());
        let old_name = old_name.unwrap_or_default();
        let extension = file.extension().map(|ext| ext.to_string_lossy().into_owned());
        let extension = extension.unwrap_or_default();
        // The folder is listed once, in the background, so each key does no disk work.
        let siblings: Rc<RefCell<HashSet<String>>> = Rc::default();
        let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let reading = cx.background_spawn(async move { child_names(&folder) });
        cx.spawn({
            let siblings = siblings.clone();
            async move |_, _| *siblings.borrow_mut() = reading.await
        })
        .detach();
        let validate: Validate = Rc::new({
            let old_name = old_name.clone();
            move |name| match validate_file_name(name) {
                Err(error) => Some(error.to_string()),
                Ok(()) if name == old_name => None,
                Ok(()) if siblings.borrow().contains(&format!("{name}.{extension}")) => {
                    Some(format!("Já existe {name}.{extension} aqui."))
                }
                Ok(()) => None,
            }
        });
        let this = cx.weak_entity();
        let weak = editor.downgrade();
        let on_name: OnName = Box::new({
            let old_name = old_name.clone();
            move |name, window, cx| {
                if name == old_name {
                    return;
                }
                // The tree is still closing its field: change it after that.
                window.defer(cx, move |window, cx| {
                    this.update(cx, |this, cx| {
                        let Some(editor) = weak.upgrade() else { return };
                        this.rename_solution_to(&editor, file, &name, window, cx);
                    })
                    .ok();
                });
            }
        });
        let request = NameRequest {
            place: NamePlace::Rename,
            initial: old_name.clone(),
            select: Some(0..old_name.len()),
            validate,
            on_name,
        };
        let explorer = editor.read(cx).explorer().clone();
        explorer.update(cx, |explorer, cx| explorer.name_in_tree(&target, request, window, cx));
    }

    fn rename_solution_to(
        &mut self,
        editor: &Entity<EditorView>,
        old: PathBuf,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The open session is read here; the disk work (saving, renaming, reading the solution)
        // runs in the background, and the window is updated when it is done.
        let session = self.session(cx);
        let sessions = self.sessions.clone();
        let name = name.to_owned();
        let working = cx.background_spawn({
            let old = old.clone();
            async move {
                // The session is saved under the old name first, so nothing is lost in the move.
                if let Some((solution, session)) = session
                    && let Err(error) = sessions.save(&solution, &session)
                {
                    eprintln!("Não foi possível guardar a sessão: {error}");
                }
                let new = rename_solution(&old, &name).map_err(|error| error.to_string())?;
                match Solution::open(&new) {
                    Ok(solution) => {
                        let moved =
                            sessions.rename(&old, &new).err().map(|error| error.to_string());
                        Ok((new, solution, moved))
                    }
                    Err(error) => {
                        // The solution cannot be read under the new name: put the file back, so the
                        // disk, the tabs, the recents and the session keep pointing at the same path.
                        let old_name =
                            old.file_name().map(|name| name.to_string_lossy().into_owned());
                        let undone = rename_solution(&new, &old_name.unwrap_or_default());
                        Err(match undone {
                            Ok(_) => error.to_string(),
                            Err(undo) => format!("{error}. O nome também não foi desfeito: {undo}"),
                        })
                    }
                }
            }
        });
        let editor = editor.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let result = working.await;
            this.update_in(cx, |this, window, cx| match result {
                Err(message) => notify_error(message, window, cx),
                Ok((new, solution, moved)) => {
                    if let Some(error) = moved {
                        notify_error(
                            format!("Não foi possível mover a sessão: {error}"),
                            window,
                            cx,
                        );
                    }
                    if let Some(editor) = editor.upgrade() {
                        editor.update(cx, |editor, cx| {
                            editor.remap_paths(&old, &new, cx);
                            editor.set_solution(solution, cx);
                            editor
                                .explorer()
                                .update(cx, |explorer, cx| explorer.reveal(new.clone(), cx));
                        });
                    }
                    this.navigation.remap(&old, &new);
                    if let Some((language, _)) = &this.language {
                        language.read(cx).did_rename_files(&[(old.clone(), new.clone())]);
                    }
                    this.last_session = Default::default();
                    this.update_recents(move |recents| recents.replace(&old, &new), window, cx);
                    this.schedule_session_save(cx);
                }
            })
            .ok();
        })
        .detach();
    }
}
