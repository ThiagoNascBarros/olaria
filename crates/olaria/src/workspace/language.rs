//! C# service: startup, package restore and commands at the cursor.

use crate::views::editor::OutputSource;
use std::path::PathBuf;

use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Window};
use olaria_core::{
    editing::{
        document::{Document, IfChanged},
        edits,
    },
    language::csharp::uri_to_path,
};

use super::{Workspace, notify_error};
use crate::{
    integrations::language::{
        CSharp, FileEdits, LanguageEvent, LanguageStatus, OpenTexts, WebEvent, WebLanguages,
    },
    views::editor::{DocumentPanel, EditorView},
};

impl Workspace {
    pub(super) fn start_language(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        let solution = editor.read(cx).solution().clone();
        let dotnet = self.language_dotnet(cx);
        let options = self.settings.language.clone();
        let language = cx.new(|cx| CSharp::new(solution, dotnet, &self.dirs, options, cx));
        let editor = editor.downgrade();
        let subscriptions = [
            cx.observe(&language, {
                let editor = editor.clone();
                move |_, language, cx| {
                    let text = match language.read(cx).status() {
                        LanguageStatus::Installing => "C#: instalando...".into(),
                        LanguageStatus::Loading => "C#: carregando...".into(),
                        LanguageStatus::Ready => "C# pronto".into(),
                        LanguageStatus::Failed(_) => SharedString::from("C# indisponível"),
                    };
                    editor.update(cx, |editor, cx| editor.set_language_status(text, cx)).ok();
                }
            }),
            cx.subscribe(&language, move |this, _, event: &LanguageEvent, cx| match event {
                LanguageEvent::Problems => this.update_problems(cx),
                LanguageEvent::Log(line) => this.log(OutputSource::Language, line.clone(), cx),
                LanguageEvent::NeedsRestore(projects) => this.restore(projects.clone(), cx),
            }),
        ];
        self.language = Some((language, subscriptions));
        let root = editor.upgrade().map(|editor| editor.read(cx).solution().root.clone());
        let tools = self.dirs.tools_dir();
        let web = cx.new(|_| WebLanguages::new(&tools, root.unwrap_or_default()));
        let subscription = cx.subscribe(&web, |this, _, event: &WebEvent, cx| match event {
            WebEvent::Log(line) => this.log(OutputSource::Language, line.clone(), cx),
        });
        self.web = Some((web, subscription));
    }

    pub(super) fn attach_language(
        &mut self,
        panel: &Entity<DocumentPanel>,
        cx: &mut Context<Self>,
    ) {
        if let Some((language, _)) = &self.language {
            language.update(cx, |language, cx| language.attach(panel, cx));
        }
        if let Some((web, _)) = &self.web {
            web.update(cx, |web, cx| web.attach(panel, cx));
        }
        crate::integrations::data::DataSupport::attach(panel, cx);
        if let Some(editor) = self.editor() {
            let tests = editor.read(cx).tests().clone();
            panel.update(cx, |panel, cx| panel.set_lens_tests(&tests, cx));
            let debugger = editor.read(cx).debugger().clone();
            debugger.update(cx, |debugger, cx| debugger.attach(panel, cx));
            let bookmarks = editor.read(cx).bookmarks().clone();
            bookmarks.update(cx, |store, cx| store.attach(panel, &debugger, cx));
        }
    }

    /// The code inside a peek asks the C# server like a tab, about the file's text.
    pub(super) fn attach_language_to_peek(
        &mut self,
        code: &Entity<DocumentPanel>,
        cx: &mut Context<Self>,
    ) {
        if let Some((language, _)) = &self.language {
            language.update(cx, |language, cx| language.provide(code, cx));
        }
    }

    /// Downloads the missing packages, so the C# server understands the references.
    pub(super) fn restore(&mut self, projects: Vec<PathBuf>, cx: &mut Context<Self>) {
        let dotnet = self.dotnet.clone();
        let (sender, lines) = async_channel::unbounded();
        let restoring = cx.background_spawn(async move {
            for project in projects {
                let folder = project.parent().unwrap_or(&project).to_path_buf();
                let arguments = ["restore".into(), project.into_os_string()];
                let result = dotnet.run(&arguments, &folder, &|line| {
                    sender.try_send(line).ok();
                });
                if let Err(error) = result {
                    sender.try_send(error.to_string()).ok();
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Ok(line) = lines.recv().await {
                this.update(cx, |this, cx| this.log(OutputSource::Language, line, cx)).ok();
            }
            restoring.await;
        })
        .detach();
    }

    /// The active document and the C# service, for a command at the cursor.
    /// In a peek, it is the peeked code.
    pub(super) fn language_target(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<(Entity<CSharp>, Entity<DocumentPanel>)> {
        let active = self.editor()?.read(cx).active()?;
        let panel = active.read(cx).peeked_code(window, cx).unwrap_or_else(|| active.clone());
        Some((self.language.as_ref()?.0.clone(), panel))
    }

    pub(super) fn find_references(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((language, panel)) = self.language_target(window, cx) else { return };
        let Some(editor) = self.editor().cloned() else { return };
        let Some(request) = language.read(cx).references(&panel, cx) else { return };
        let word = panel.read(cx).word_at_cursor(cx);
        cx.spawn_in(window, async move |_, cx| {
            let locations = match request.await {
                Ok(locations) => locations,
                Err(error) => {
                    cx.update(|window, cx| notify_error(error.to_string(), window, cx)).ok();
                    return;
                }
            };
            let unsaved = editor.read_with(cx, |editor, cx| editor.unsaved_texts(cx));
            let describing = cx.background_spawn(async move {
                let locations: Vec<_> = locations
                    .into_iter()
                    .filter_map(|location| {
                        let (start, end) = (location.range.start, location.range.end);
                        let range = (start.line, start.character)..(end.line, end.character);
                        Some((uri_to_path(location.uri.as_str())?, range))
                    })
                    .collect();
                edits::describe_locations(&locations, &unsaved)
            });
            let results = describing.await;
            editor
                .update_in(cx, |editor, window, cx| {
                    editor.show_locations(&format!("Referências a {word}"), results, window, cx);
                })
                .ok();
        })
        .detach();
    }

    pub(super) fn format_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // JSON and XML are formatted by the Olaria itself.
        let active = self.editor().and_then(|editor| editor.read(cx).active().cloned());
        if let Some(panel) = active
            && let Some(result) = crate::integrations::data::format(&panel, window, cx)
        {
            if let Err(message) = result {
                notify_error(message, window, cx);
            }
            return;
        }
        // CSS, HTML, JavaScript and TypeScript go to their own servers.
        let web = self.web.as_ref().map(|(web, _)| web.clone());
        let active = self.editor().and_then(|editor| editor.read(cx).active().cloned());
        if let (Some(web), Some(panel)) = (web, active)
            && web.read(cx).handles(panel.read(cx).document().path())
        {
            let indent = panel.read(cx).indent(cx);
            let request = web.update(cx, |web, cx| web.format(&panel, indent, cx));
            if let Some(request) = request {
                self.apply_format(panel, request, window, cx);
            }
            return;
        }
        let Some((language, panel)) = self.language_target(window, cx) else { return };
        let indent = panel.read(cx).indent(cx);
        let Some(request) = language.read(cx).format(&panel, indent, cx) else { return };
        self.apply_format(panel, request, window, cx);
    }

    fn apply_format(
        &mut self,
        panel: Entity<DocumentPanel>,
        request: impl std::future::Future<
            Output = anyhow::Result<Vec<olaria_core::editing::edits::PositionEdit>>,
        > + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = panel.read(cx).text(cx);
        cx.spawn_in(window, async move |_, cx| {
            let result = request.await;
            panel
                .update_in(cx, |panel, window, cx| match result {
                    // The positions apply to the sent text; if it changed, the response is useless.
                    Ok(edits) if panel.text(cx) == before => {
                        panel.apply_position_edits(&edits, window, cx);
                    }
                    Ok(_) => {}
                    Err(error) => notify_error(error.to_string(), window, cx),
                })
                .ok();
        })
        .detach();
    }

    /// Applies edits across several files: open ones via the editor, the others directly on disk.
    /// Applies edits meant for the texts in `before`. If any has changed since, changes nothing:
    /// the positions would land in the wrong place.
    pub(super) fn apply_file_edits(
        &mut self,
        files: FileEdits,
        before: &OpenTexts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let is_stale = files.iter().any(|(path, _)| {
            let panel = editor.read(cx).find(path, cx);
            panel.is_some_and(|panel| before.get(path) != Some(&panel.read(cx).text(cx)))
        });
        if is_stale {
            return notify_error("O código mudou durante o pedido. Tente outra vez.", window, cx);
        }
        let mut closed = Vec::new();
        for (path, edits) in files {
            match editor.read(cx).find(&path, cx) {
                Some(panel) => {
                    panel.update(cx, |panel, cx| panel.apply_position_edits(&edits, window, cx));
                }
                None => closed.push((path, edits)),
            }
        }
        if closed.is_empty() {
            return;
        }
        let writing = cx.background_spawn(async move {
            let mut errors = Vec::new();
            for (path, changes) in closed {
                let result = Document::open_or_create(&path).and_then(|(mut document, text)| {
                    document.save(&edits::apply(&text, &changes), IfChanged::Fail)
                });
                errors.extend(result.err().map(|error| error.to_string()));
            }
            errors
        });
        cx.spawn_in(window, async move |_, cx| {
            let errors = writing.await;
            if !errors.is_empty() {
                cx.update(|window, cx| notify_error(errors.join("\n"), window, cx)).ok();
            }
        })
        .detach();
    }
}
