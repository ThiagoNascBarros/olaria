//! Mensagens JSON com cabeçalho `Content-Length`, usadas pelo LSP e pelo DAP, e um cliente LSP.

use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicI64, Ordering},
        mpsc,
    },
    thread,
};

use serde_json::{Value, json};

/// Uma resposta maior que isto é sinal de fluxo corrompido, não de dados de verdade.
const MAX_MESSAGE: usize = 256 * 1024 * 1024;

pub fn write_message(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()
}

/// Lê a próxima mensagem. `None` quando o outro lado fechou o fluxo entre mensagens.
pub fn read_message(reader: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim();
        if line.is_empty() {
            match length {
                Some(_) => break,
                None => continue,
            }
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok().filter(|length| *length <= MAX_MESSAGE);
        }
    }
    let mut body = vec![0; length.unwrap_or_default()];
    reader.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body)?))
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum RpcError {
    #[error("{message}")]
    Server { code: i64, message: String },
    #[error("O servidor foi encerrado.")]
    Closed,
}

/// O que o servidor manda sem ter sido perguntado.
#[derive(Debug, Clone)]
pub enum Incoming {
    Notification {
        method: String,
        params: Value,
    },
    /// Precisa de resposta por [`LspClient::respond`].
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Closed,
}

type Reply = Box<dyn FnOnce(Result<Value, RpcError>) + Send>;
/// `None` depois que o servidor fechou: ninguém mais vai responder.
type Replies = Option<HashMap<i64, Reply>>;
type Pending = Arc<Mutex<Replies>>;

/// Cliente de um servidor LSP em outro processo. Descartar encerra o processo.
pub struct LspClient {
    outgoing: mpsc::Sender<Value>,
    pending: Pending,
    next_id: AtomicI64,
    child: Child,
}

impl LspClient {
    /// Inicia o servidor. `on_incoming` roda na thread de leitura, então deve só repassar.
    pub fn start(
        command: &mut Command,
        on_incoming: impl Fn(Incoming) + Send + 'static,
    ) -> io::Result<Self> {
        let mut child =
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("o processo não expôs entrada e saída"));
        };
        let (outgoing, queue) = mpsc::channel::<Value>();
        let pending: Pending = Arc::new(Mutex::new(Some(HashMap::new())));

        let mut stdin = stdin;
        thread::spawn(move || {
            while let Ok(message) = queue.recv() {
                if write_message(&mut stdin, &message).is_err() {
                    break;
                }
            }
        });
        let replies = pending.clone();
        thread::spawn(move || read_loop(stdout, &replies, on_incoming));
        Ok(Self { outgoing, pending, next_id: AtomicI64::new(1), child })
    }

    /// Envia um pedido. `reply` roda na thread de leitura, ou já aqui se o servidor caiu.
    pub fn request(
        &self,
        method: &str,
        params: Value,
        reply: impl FnOnce(Result<Value, RpcError>) + Send + 'static,
    ) -> i64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        match &mut *lock(&self.pending) {
            Some(replies) => {
                replies.insert(id, Box::new(reply));
            }
            None => {
                reply(Err(RpcError::Closed));
                return id;
            }
        }
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        // Se a escrita falhar, o servidor caiu, e a thread de leitura recusa o que ficou pendente.
        self.outgoing.send(message).ok();
        id
    }

    pub fn notify(&self, method: &str, params: Value) {
        // Se o servidor caiu, a thread de leitura já avisou com `Incoming::Closed`.
        self.outgoing.send(json!({"jsonrpc": "2.0", "method": method, "params": params})).ok();
    }

    pub fn respond(&self, id: Value, result: Value) {
        self.outgoing.send(json!({"jsonrpc": "2.0", "id": id, "result": result})).ok();
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        // O servidor não tem estado a salvar, então não vale a espera do `shutdown`.
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

fn lock(pending: &Mutex<Replies>) -> std::sync::MutexGuard<'_, Replies> {
    pending.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read_loop(stdout: impl Read, pending: &Pending, on_incoming: impl Fn(Incoming)) {
    let mut reader = BufReader::new(stdout);
    while let Ok(Some(mut message)) = read_message(&mut reader) {
        let method = message.get("method").and_then(Value::as_str).map(str::to_owned);
        let id = message.get("id").filter(|id| !id.is_null()).cloned();
        let params = message.get_mut("params").map(Value::take).unwrap_or_default();
        match (method, id) {
            (Some(method), Some(id)) => on_incoming(Incoming::Request { id, method, params }),
            (Some(method), None) => on_incoming(Incoming::Notification { method, params }),
            (None, Some(id)) => {
                let reply = id.as_i64().and_then(|id| lock(pending).as_mut()?.remove(&id));
                if let Some(reply) = reply {
                    reply(match message.get("error") {
                        Some(error) => Err(RpcError::Server {
                            code: error["code"].as_i64().unwrap_or_default(),
                            message: error["message"].as_str().unwrap_or_default().to_owned(),
                        }),
                        None => Ok(message.get_mut("result").map(Value::take).unwrap_or_default()),
                    });
                }
            }
            (None, None) => {}
        }
    }
    let unanswered = lock(pending).take().unwrap_or_default();
    for (_, reply) in unanswered {
        reply(Err(RpcError::Closed));
    }
    on_incoming(Incoming::Closed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_with_extra_headers() {
        let mut bytes = Vec::new();
        write_message(&mut bytes, &json!({"texto": "ação"})).unwrap();
        bytes.extend(b"Content-Type: x\r\ncontent-length: 2\r\n\r\n{}");
        let mut reader = bytes.as_slice();
        assert_eq!(read_message(&mut reader).unwrap(), Some(json!({"texto": "ação"})));
        assert_eq!(read_message(&mut reader).unwrap(), Some(json!({})));
        assert_eq!(read_message(&mut reader).unwrap(), None);
    }

    #[test]
    fn truncated_message_is_an_error() {
        let mut reader = &b"Content-Length: 10\r\n\r\n{}"[..];
        assert!(read_message(&mut reader).is_err());
    }

    #[test]
    fn requests_to_a_dead_server_fail_instead_of_waiting() {
        let (sender, receiver) = mpsc::channel();
        let closed = sender.clone();
        let client = LspClient::start(&mut Command::new("true"), move |incoming| {
            if matches!(incoming, Incoming::Closed) {
                closed.send("fechou".to_owned()).ok();
            }
        })
        .unwrap();
        assert_eq!(receiver.recv().unwrap(), "fechou");
        client.request("a", json!({}), move |result| {
            sender.send(result.unwrap_err().to_string()).ok();
        });
        let answer = receiver.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(answer, "O servidor foi encerrado.");
    }
}
