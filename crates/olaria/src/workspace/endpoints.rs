//! "Gerenciador de Pontos de Extremidade" and "Gerar solicitação" (OLARIA-069).

use gpui_kit::{AppContext as _, Context, Entity, InteractiveElement as _, Stateful, Window};
use olaria_core::dotnet::endpoints::{self, Endpoint};

use super::{Workspace, notify_error};
use crate::{
    actions::ShowEndpoints,
    views::editor::{EditorView, EndpointsEvent},
};

/// Adds the request to the `.http` file of the project and says on which line it starts.
fn write_request(endpoint: &Endpoint) -> std::io::Result<(std::path::PathBuf, u32)> {
    let file = endpoints::http_file(&endpoint.project);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let address = endpoints::host_address(&endpoint.project);
    let text = endpoints::add_request(&text, endpoint, &address);
    std::fs::write(&file, &text)?;
    let start = format!("{} {{{{", endpoint.verb);
    let lines: Vec<_> = text.lines().collect();
    let line = lines.iter().rposition(|line| line.starts_with(&start)).unwrap_or_default();
    Ok((file, u32::try_from(line).unwrap_or_default()))
}

impl Workspace {
    pub(super) fn endpoints_actions(
        root: Stateful<gpui_kit::Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        root.on_action(cx.listener(|this, _: &ShowEndpoints, window, cx| {
            if let Some(editor) = this.editor().cloned() {
                editor.update(cx, |editor, cx| editor.show_endpoints(window, cx));
                this.refresh_endpoints(cx);
            }
        }))
    }

    /// Reads the endpoints again, in the background.
    pub(super) fn refresh_endpoints(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let Some(panel) = editor.read(cx).endpoints_panel() else { return };
        let solution = editor.read(cx).solution().clone();
        let reading = cx.background_spawn(async move { endpoints::discover(&solution) });
        let panel = panel.downgrade();
        cx.spawn(async move |_, cx| {
            let found = reading.await;
            panel.update(cx, |panel, cx| panel.set_endpoints(found, cx)).ok();
        })
        .detach();
    }

    pub(super) fn on_endpoints_event(
        &mut self,
        editor: &Entity<EditorView>,
        event: &EndpointsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EndpointsEvent::Open(path, line) => {
                self.open_file(editor, path.clone(), Some((*line, 0)), window, cx);
            }
            EndpointsEvent::Refresh => self.refresh_endpoints(cx),
            EndpointsEvent::Generate(endpoint) => match write_request(endpoint) {
                Ok((file, line)) => {
                    self.refresh(cx);
                    // An open `.http` tab reads the file again before going to the request.
                    let open = editor.read(cx).find(&file, cx);
                    let editor = editor.clone();
                    cx.spawn_in(window, async move |this, cx| {
                        if let Some(panel) = open {
                            Self::reload(&panel, file.clone(), cx).await;
                        }
                        this.update_in(cx, |this, window, cx| {
                            this.open_file(&editor, file, Some((line, 0)), window, cx);
                        })
                        .ok();
                    })
                    .detach();
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            },
        }
    }
}
