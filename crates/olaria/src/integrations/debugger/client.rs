//! Requests to the debug adapter and reading the responses.

use std::path::PathBuf;

use olaria_core::{
    debug::{
        dap::DapClient,
        eval::{Variable, storage},
        frames::readable,
    },
    protocol::rpc::RpcError,
};
use serde_json::{Value, json};

use super::Frame;

pub(super) fn request(
    client: &DapClient,
    command: &str,
    arguments: Value,
) -> impl Future<Output = Result<Value, RpcError>> + use<> {
    let (sender, receiver) = async_channel::bounded(1);
    client.request(command, arguments, move |result| {
        sender.try_send(result).ok();
    });
    async move { receiver.recv().await.unwrap_or(Err(RpcError::Closed)) }
}

/// How many items of a collection the tree shows.
const SHOWN_ITEMS: usize = 100;

async fn variables(client: &DapClient, arguments: Value) -> Vec<Variable> {
    let Ok(body) = request(client, "variables", arguments).await else { return Vec::new() };
    body["variables"].as_array().into_iter().flatten().map(Variable::from_json).collect()
}

pub(super) async fn load_variables(client: &DapClient, reference: i64) -> Vec<Variable> {
    variables(client, json!({"variablesReference": reference})).await
}

/// What is inside `variable`: the items first, when it is a collection, and then its members.
pub(super) async fn load_children(client: &DapClient, variable: &Variable) -> Vec<Variable> {
    if !variable.is_collection() {
        return load_variables(client, variable.reference).await;
    }
    let (mut items, more, members) = load_items(client, variable, SHOWN_ITEMS).await;
    if more {
        let value = format!("só os primeiros {SHOWN_ITEMS} itens aparecem aqui");
        items.push(Variable { name: "...".to_owned(), value, ..Variable::default() });
    }
    items.extend(members);
    items
}

/// The first items of a collection, whether there are more, and its own members.
pub(super) async fn load_items(
    client: &DapClient,
    variable: &Variable,
    limit: usize,
) -> (Vec<Variable>, bool, Vec<Variable>) {
    let page = |reference: i64, count: usize| json!({"variablesReference": reference, "start": 0, "count": count});
    let Some(storage) = storage(&variable.kind) else {
        // An array: one more than wanted tells if there are more.
        let mut items = variables(client, page(variable.reference, limit + 1)).await;
        let more = items.len() > limit;
        items.truncate(limit);
        return (items, more, Vec::new());
    };
    let members = load_variables(client, variable.reference).await;
    let member = |name: &str| members.iter().find(|member| member.name == name);
    let size = member(storage.size).and_then(|size| size.value.parse::<usize>().ok());
    let (size, array) = match (size.unwrap_or_default(), member(storage.items)) {
        (1.., Some(array)) if array.reference != 0 => (size.unwrap_or_default(), array.reference),
        _ => return (Vec::new(), false, members),
    };
    let slots = variables(client, page(array, size.min(limit))).await;
    if !storage.entries {
        return (slots, size > limit, members);
    }
    // Asked together: each answer comes in the order of the requests.
    let asked = |slot: &Variable| {
        request(client, "variables", json!({"variablesReference": slot.reference}))
    };
    let entries: Vec<_> = slots.iter().map(asked).collect();
    let mut items = Vec::new();
    for entry in entries {
        let Ok(body) = entry.await else { continue };
        let fields = body["variables"].as_array().into_iter().flatten();
        let fields: Vec<_> = fields.map(Variable::from_json).collect();
        let field = |name: &str| fields.iter().find(|it| it.name.eq_ignore_ascii_case(name));
        // A slot left by something removed points to the next free one.
        let is_free = field("next").and_then(|next| next.value.parse::<i64>().ok()) < Some(-1);
        if is_free {
            continue;
        }
        let name = match field("key") {
            Some(key) => format!("[{}]", key.value),
            None => format!("[{}]", items.len()),
        };
        items.extend(field("value").map(|value| Variable { name, ..value.clone() }));
    }
    (items, size > limit, members)
}

pub(super) fn parse_frames(body: &Value) -> Vec<Frame> {
    let frames = body["stackFrames"].as_array().into_iter().flatten();
    frames
        .map(|frame| {
            let line = frame["line"].as_u64().and_then(|line| u32::try_from(line).ok());
            let path = frame["source"]["path"].as_str().map(PathBuf::from);
            Frame {
                id: frame["id"].as_i64().unwrap_or_default(),
                name: readable(frame["name"].as_str().unwrap_or_default()),
                source: path.zip(line.and_then(|line| line.checked_sub(1))),
            }
        })
        .collect()
}
