//! Where a symbol is defined, implemented and inherited from, and its hierarchies (OLARIA-042).

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::Result;
use gpui_kit::{App, Entity};
use olaria_core::{
    language::{
        csharp::path_to_uri,
        hierarchy::{Item, Link, Question, Relation, items, links},
        navigation::{Target, base_member, targets},
    },
    navigation::{Symbol, symbols},
    protocol::rpc::LspClient,
};
use serde_json::{Value, json};

use super::{
    CSharp, LanguageStatus,
    convert::{request, utf16_position},
};
use crate::views::editor::DocumentPanel;

/// How far up "Ir para Base" looks, in types.
const MAX_BASES: usize = 50;

/// A place as the server counts it.
type Place = (PathBuf, (u32, u32));

/// What to look for from the symbol at the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    Definition,
    Implementation,
    TypeDefinition,
    Base,
}

impl Destination {
    /// "Ir para Base" has no request of its own.
    fn method(self) -> &'static str {
        match self {
            Self::Definition | Self::Base => "textDocument/definition",
            Self::Implementation => "textDocument/implementation",
            Self::TypeDefinition => "textDocument/typeDefinition",
        }
    }
}

fn params((path, (line, character)): &Place) -> Value {
    json!({
        "textDocument": {"uri": path_to_uri(path)},
        "position": {"line": line, "character": character},
    })
}

fn place_of(target: &Target) -> Place {
    (target.path.clone(), target.range.start)
}

/// The place of the cursor.
fn cursor_place(panel: &Entity<DocumentPanel>, cx: &App) -> Place {
    let panel = panel.read(cx);
    let editor = panel.editor().read(cx);
    let position = utf16_position(editor.text(), editor.cursor());
    (panel.document().path().to_path_buf(), (position.line, position.character))
}

impl CSharp {
    pub fn is_ready(&self) -> bool {
        self.status == LanguageStatus::Ready
    }

    pub(super) fn ready_client(&self) -> Option<Arc<LspClient>> {
        self.client.clone().filter(|_| self.is_ready())
    }

    /// The places of the symbol at the cursor. `None` until the server is ready.
    pub fn find(
        &self,
        destination: Destination,
        panel: &Entity<DocumentPanel>,
        cx: &App,
    ) -> Option<impl Future<Output = Result<Vec<Target>>> + use<>> {
        let client = self.ready_client()?;
        let place = cursor_place(panel, cx);
        Some(async move {
            let found = targets(&request(&client, destination.method(), params(&place)).await?);
            match (destination, found.first()) {
                (Destination::Base, Some(definition)) => bases(&client, definition).await,
                (Destination::Base, None) => Ok(Vec::new()),
                _ => Ok(found),
            }
        })
    }

    /// Where what is at a place is declared. `None` until the server is ready.
    pub fn definition_of(
        &self,
        place: Place,
    ) -> Option<impl Future<Output = Result<Vec<Target>>> + use<>> {
        let client = self.ready_client()?;
        Some(async move {
            Ok(targets(&request(&client, "textDocument/definition", params(&place)).await?))
        })
    }

    /// The root of a hierarchy: what is at the cursor.
    pub fn hierarchy_at_cursor(
        &self,
        types: bool,
        panel: &Entity<DocumentPanel>,
        cx: &App,
    ) -> Option<impl Future<Output = Result<Option<Item>>> + use<>> {
        self.hierarchy_at(types, cursor_place(panel, cx))
    }

    pub fn hierarchy_at(
        &self,
        types: bool,
        place: Place,
    ) -> Option<impl Future<Output = Result<Option<Item>>> + use<>> {
        let client = self.ready_client()?;
        Some(async move {
            // The server describes what is declared at a place, so a use goes to it first.
            let found =
                targets(&request(&client, "textDocument/definition", params(&place)).await?);
            let place = found.first().map_or(place, place_of);
            prepare(&client, types, &place).await
        })
    }

    /// The next level of a hierarchy.
    pub fn hierarchy_links(
        &self,
        question: Question,
    ) -> Option<impl Future<Output = Result<Vec<Link>>> + use<>> {
        let client = self.ready_client()?;
        Some(async move { related(&client, question.relation, &question.item).await })
    }
}

async fn prepare(client: &LspClient, types: bool, place: &Place) -> Result<Option<Item>> {
    let method = match types {
        true => "textDocument/prepareTypeHierarchy",
        false => "textDocument/prepareCallHierarchy",
    };
    Ok(items(&request(client, method, params(place)).await?).into_iter().next())
}

async fn related(client: &LspClient, relation: Relation, item: &Item) -> Result<Vec<Link>> {
    let answer = request(client, relation.method(), item.params()).await?;
    Ok(links(relation, item, &answer))
}

async fn symbols_of(client: &LspClient, path: &Path) -> Result<Vec<Symbol>> {
    let params = json!({"textDocument": {"uri": path_to_uri(path)}});
    let answer = request(client, "textDocument/documentSymbol", params).await?;
    Ok(symbols::from_document_symbols(&answer, path))
}

/// The base types of a type, or the member of the nearest base type that a member overrides or
/// implements.
async fn bases(client: &LspClient, definition: &Target) -> Result<Vec<Target>> {
    let Some(owner) = prepare(client, true, &place_of(definition)).await? else {
        return Ok(Vec::new());
    };
    let supertypes = related(client, Relation::BaseTypes, &owner).await?;
    if owner.target.range.start == definition.range.start {
        return Ok(supertypes.into_iter().map(|link| link.item.target).collect());
    }
    let start = definition.range.start;
    let declared = symbols_of(client, &definition.path).await?;
    let Some(member) = declared.into_iter().find(|it| (it.line, it.column) == start) else {
        return Ok(Vec::new());
    };
    let mut queue: VecDeque<Item> = supertypes.into_iter().map(|link| link.item).collect();
    for _ in 0..MAX_BASES {
        let Some(base) = queue.pop_front() else { break };
        let symbols = symbols_of(client, &base.target.path).await?;
        if let Some(found) = base_member(&member, base.short_name(), &symbols) {
            let at = (found.line, found.column);
            return Ok(vec![Target { path: found.path.clone(), range: at..at }]);
        }
        let next = related(client, Relation::BaseTypes, &base).await?;
        queue.extend(next.into_iter().map(|link| link.item));
    }
    Ok(Vec::new())
}
