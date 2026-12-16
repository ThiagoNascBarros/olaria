//! Pedidos ao adaptador de depuração e leitura das respostas.

use std::path::PathBuf;

use olaria_core::{debug::dap::DapClient, protocol::rpc::RpcError};
use serde_json::{Value, json};

use super::{Frame, Variable};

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

pub(super) async fn load_variables(client: &DapClient, reference: i64) -> Vec<Variable> {
    let body = request(client, "variables", json!({"variablesReference": reference})).await;
    let Ok(body) = body else { return Vec::new() };
    let parse = |value: &Value| {
        let text = |field: &str| value[field].as_str().unwrap_or_default().to_owned();
        Variable {
            name: text("name"),
            value: text("value"),
            kind: text("type"),
            reference: value["variablesReference"].as_i64().unwrap_or_default(),
        }
    };
    body["variables"].as_array().into_iter().flatten().map(parse).collect()
}

pub(super) fn parse_frames(body: &Value) -> Vec<Frame> {
    let frames = body["stackFrames"].as_array().into_iter().flatten();
    frames
        .map(|frame| {
            let line = frame["line"].as_u64().and_then(|line| u32::try_from(line).ok());
            let path = frame["source"]["path"].as_str().map(PathBuf::from);
            Frame {
                id: frame["id"].as_i64().unwrap_or_default(),
                name: frame["name"].as_str().unwrap_or_default().to_owned(),
                source: path.zip(line.and_then(|line| line.checked_sub(1))),
            }
        })
        .collect()
}
