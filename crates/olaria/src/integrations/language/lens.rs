//! The references of each member, for CodeLens (OLARIA-047).

use std::path::PathBuf;

use anyhow::Result;
use gpui_kit::{App, AppContext as _, Task, WeakEntity, component::input::Rope};
use lsp_types::Location;
use olaria_core::language::csharp::{path_to_uri, uri_to_path};
use serde_json::json;

use super::{CSharp, cancellable};
use crate::views::editor::lens::{LensSource, Use};

pub(super) struct Lenses {
    pub(super) service: WeakEntity<CSharp>,
    pub(super) path: PathBuf,
}

impl LensSource for Lenses {
    fn uses(
        &self,
        text: &Rope,
        (line, character): (u32, u32),
        cx: &mut App,
    ) -> Option<Task<Result<Vec<Use>>>> {
        // `textDocument/codeLens` only counts; this also says where, which the list and the tests
        // need, for the same work in the server.
        let service = self.service.upgrade()?;
        let client = service.read(cx).ready_client()?;
        let text = text.to_string();
        service.update(cx, |service, _| service.sync(&self.path, &text));
        let params = json!({
            "textDocument": {"uri": path_to_uri(&self.path)},
            "position": {"line": line, "character": character},
            "context": {"includeDeclaration": false},
        });
        let request = cancellable(client, "textDocument/references", params);
        Some(cx.background_spawn(async move {
            let found: Option<Vec<Location>> = serde_json::from_value(request.await?)?;
            let places = found.unwrap_or_default().into_iter().filter_map(|it| {
                let (start, end) = (it.range.start, it.range.end);
                let range = (start.line, start.character)..(end.line, end.character);
                Some((uri_to_path(it.uri.as_str())?, range))
            });
            Ok(places.collect())
        }))
    }
}
