//! Arquivos `.http`: requisições escritas como texto e o envio delas pelo `curl`.

use std::{
    collections::HashMap,
    fmt::Write as _,
    io::{self, Write as _},
    process::{Command, Stdio},
    time::Duration,
};

use jiff::Timestamp;

/// Uma requisição como foi escrita, com as variáveis ainda por trocar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Texto depois de `###`, se houver.
    pub name: String,
    /// Linha do método e do endereço, a partir de 0.
    pub line: usize,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpFile {
    pub variables: HashMap<String, String>,
    pub requests: Vec<Request>,
}

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("A variável {{{{{0}}}}} não foi definida neste arquivo.")]
    UnknownVariable(String),
    #[error("As variáveis deste arquivo citam umas às outras sem fim.")]
    EndlessVariables,
    #[error("O endereço precisa começar com http:// ou https://.")]
    BadUrl,
    #[error("O curl não foi encontrado. Instale o pacote curl para enviar requisições.")]
    NoCurl,
    #[error("{0}")]
    Failed(String),
    #[error("Não foi possível enviar: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Response {
    /// Como `200 OK`.
    pub status: String,
    pub code: u16,
    pub headers: String,
    pub body: String,
    pub size: usize,
    pub duration: Duration,
}

impl Response {
    pub fn is_json(&self) -> bool {
        let mut headers = self.headers.lines();
        headers.any(|line| {
            let line = line.to_ascii_lowercase();
            line.starts_with("content-type:") && line.contains("json")
        })
    }
}

/// Lê o arquivo no mesmo formato do Visual Studio.
pub fn parse(text: &str) -> HttpFile {
    let mut file = HttpFile::default();
    let mut name = String::new();
    let mut current: Option<Request> = None;
    let mut in_body = false;
    for (number, line) in text.lines().enumerate() {
        if let Some(title) = line.strip_prefix("###") {
            finish(&mut file, current.take());
            title.trim().clone_into(&mut name);
            in_body = false;
            continue;
        }
        if let Some(request) = &mut current
            && in_body
        {
            request.body.push_str(line);
            request.body.push('\n');
            continue;
        }
        let line = line.trim();
        if line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        match &mut current {
            None => {
                if let Some((key, value)) =
                    line.strip_prefix('@').and_then(|line| line.split_once('='))
                {
                    file.variables.insert(key.trim().to_owned(), value.trim().to_owned());
                } else if let Some((method, url)) = request_line(line) {
                    current = Some(Request {
                        name: std::mem::take(&mut name),
                        line: number,
                        method,
                        url,
                        headers: Vec::new(),
                        body: String::new(),
                    });
                }
            }
            Some(_) if line.is_empty() => in_body = true,
            Some(request) => {
                if line.starts_with(['?', '&']) {
                    // O endereço pode continuar nas linhas seguintes, um parâmetro em cada.
                    request.url.push_str(line);
                } else if let Some((key, value)) = line.split_once(':') {
                    request.headers.push((key.trim().to_owned(), value.trim().to_owned()));
                }
            }
        }
    }
    finish(&mut file, current);
    file
}

fn finish(file: &mut HttpFile, request: Option<Request>) {
    if let Some(mut request) = request {
        request.body.truncate(request.body.trim_end().len());
        file.requests.push(request);
    }
}

/// `GET endereço HTTP/1.1`, com o método e a versão opcionais.
fn request_line(line: &str) -> Option<(String, String)> {
    let mut parts = line.split_whitespace();
    let first = parts.next()?;
    if first.starts_with("http://") || first.starts_with("https://") || first.starts_with("{{") {
        return Some(("GET".to_owned(), first.to_owned()));
    }
    if !first.chars().all(|letter| letter.is_ascii_uppercase()) {
        return None;
    }
    let mut url = line[first.len()..].trim();
    if let Some((address, version)) = url.rsplit_once(char::is_whitespace)
        && version.starts_with("HTTP/")
    {
        url = address.trim_end();
    }
    (!url.is_empty()).then(|| (first.to_owned(), url.to_owned()))
}

impl HttpFile {
    /// Requisição que ocupa a linha, ou a mais próxima acima dela.
    pub fn at(&self, line: usize) -> Option<&Request> {
        self.requests.iter().rev().find(|request| request.line <= line).or(self.requests.first())
    }

    /// Troca as variáveis de uma requisição pelos valores.
    pub fn resolve(&self, request: &Request) -> Result<Request, HttpError> {
        // Variáveis que citam outras muitas vezes cresceriam sem fim.
        let mut budget = 1000;
        let mut expand = |text: &str| self.expand(text, &mut budget);
        let mut resolved = request.clone();
        resolved.url = expand(&request.url)?;
        resolved.body = expand(&request.body)?;
        for (_, value) in &mut resolved.headers {
            *value = expand(value)?;
        }
        let url = resolved.url.to_ascii_lowercase();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(HttpError::BadUrl);
        }
        Ok(resolved)
    }

    fn expand(&self, text: &str, budget: &mut usize) -> Result<String, HttpError> {
        let mut result = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once("{{") {
            let Some((name, after)) = after.split_once("}}") else { break };
            result.push_str(before);
            let name = name.trim();
            match (generated(name), self.variables.get(name)) {
                (Some(value), _) => result.push_str(&value),
                (None, Some(value)) => {
                    *budget = budget.checked_sub(1).ok_or(HttpError::EndlessVariables)?;
                    result.push_str(&self.expand(value, budget)?);
                }
                _ => return Err(HttpError::UnknownVariable(name.to_owned())),
            }
            rest = after;
        }
        result.push_str(rest);
        Ok(result)
    }
}

/// Valores criados na hora do envio.
fn generated(name: &str) -> Option<String> {
    match name.split_whitespace().next()? {
        "$guid" | "$uuid" => {
            std::fs::read_to_string("/proc/sys/kernel/random/uuid").ok().map(|id| id.trim().into())
        }
        "$timestamp" => Some(Timestamp::now().as_second().to_string()),
        "$datetime" => Some(Timestamp::now().to_string()),
        "$randomInt" => Some((Timestamp::now().subsec_nanosecond() % 1000).to_string()),
        _ => None,
    }
}

/// Envia uma requisição já resolvida e espera a resposta.
///
/// O certificado só não é conferido nesta própria máquina, onde o do ASP.NET é de
/// desenvolvimento.
pub fn send(request: &Request) -> Result<Response, HttpError> {
    let mut body = tempfile::NamedTempFile::new()?;
    body.write_all(request.body.as_bytes())?;
    body.flush()?;
    let headers = tempfile::NamedTempFile::new()?;

    // Tudo pela entrada: argumentos, que podem ter senhas, ficam visíveis na lista de processos.
    let mut config = String::new();
    let mut option = |name: &str, value: &str| {
        writeln!(config, "{name} = \"{}\"", escape(value)).ok();
    };
    option("url", &request.url);
    if request.method == "HEAD" {
        // Com `--request HEAD`, o curl esperaria por um corpo que nunca vem.
        config.push_str("head\n");
    } else {
        option("request", &request.method);
        if !request.body.is_empty() {
            option("data-binary", &format!("@{}", body.path().display()));
        }
    }
    let mut option = |name: &str, value: &str| {
        writeln!(config, "{name} = \"{}\"", escape(value)).ok();
    };
    option("dump-header", &headers.path().display().to_string());
    option("write-out", "%{stderr}%{time_total}");
    let has_type =
        request.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
    if !request.body.is_empty() && !has_type {
        // O padrão do curl seria o de um formulário.
        option("header", "Content-Type: text/plain; charset=utf-8");
    }
    for (name, value) in &request.headers {
        match value.is_empty() {
            true => option("header", &format!("{name};")),
            false => option("header", &format!("{name}: {value}")),
        }
    }
    if is_local(&request.url) {
        config.push_str("insecure\n");
    }

    let mut child = Command::new("curl")
        // `--disable` ignora o `.curlrc`, que poderia mudar o que é enviado.
        .args(["--disable", "--silent", "--show-error", "--compressed", "--globoff"])
        .args([
            "--proto",
            "=http,https",
            "--max-time",
            "120",
            "--max-filesize",
            "50M",
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => HttpError::NoCurl,
            _ => HttpError::Io(error),
        })?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(config.as_bytes())?;
    }
    let output = child.wait_with_output()?;
    let report = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        let message =
            report.lines().find_map(|line| line.strip_prefix("curl: ")).unwrap_or(&report);
        return Err(HttpError::Failed(message.trim().to_owned()));
    }
    let headers = std::fs::read(headers.path())?;
    let headers = String::from_utf8_lossy(&headers).replace("\r\n", "\n");
    // Respostas provisórias, como `100 Continue`, vêm antes em blocos próprios.
    let headers = headers.trim_end().rsplit("\n\n").next().unwrap_or_default();
    let (first, headers) = headers.split_once('\n').unwrap_or((headers, ""));
    let status = first.split_once(' ').map(|(_, status)| status.trim()).unwrap_or_default();
    Ok(Response {
        code: status.split(' ').next().and_then(|code| code.parse().ok()).unwrap_or_default(),
        status: status.to_owned(),
        headers: headers.to_owned(),
        size: output.stdout.len(),
        duration: Duration::try_from_secs_f64(report.trim().parse().unwrap_or(0.))
            .unwrap_or_default(),
        body: match std::str::from_utf8(&output.stdout) {
            Ok(text) => text.to_owned(),
            Err(_) => format!("[conteúdo binário, {} bytes]", output.stdout.len()),
        },
    })
}

/// Valor entre aspas no arquivo de configuração do `curl`.
fn escape(value: &str) -> String {
    let value = value.replace('\\', "\\\\").replace('"', "\\\"");
    value.replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
}

fn is_local(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // O que vem antes do `@` é usuário e senha, não o endereço.
    let host = authority.rsplit('@').next().unwrap_or_default().to_ascii_lowercase();
    let host = match host.strip_prefix('[') {
        Some(host) => host.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// Deixa um JSON legível. Devolve o mesmo texto se não for JSON.
pub fn format_json(text: &str) -> String {
    if serde_json::from_str::<serde::de::IgnoredAny>(text).is_err() {
        return text.to_owned();
    }
    let (mut result, mut depth, mut quoted, mut escaped) = (String::new(), 0_usize, false, false);
    let mut letters = text.chars().peekable();
    let newline = |result: &mut String, depth: usize| {
        result.push('\n');
        result.extend(std::iter::repeat_n("  ", depth));
    };
    // Só mexe nos espaços: passar por números do Rust mudaria `228.00` para `228.0`.
    while let Some(letter) = letters.next() {
        if quoted {
            result.push(letter);
            quoted = escaped || letter != '"';
            escaped = letter == '\\' && !escaped;
            continue;
        }
        match letter {
            '"' => {
                quoted = true;
                result.push(letter);
            }
            '{' | '[' => {
                result.push(letter);
                while letters.next_if(|next| next.is_whitespace()).is_some() {}
                if let Some(close) = letters.next_if(|next| matches!(next, '}' | ']')) {
                    result.push(close);
                } else {
                    depth += 1;
                    newline(&mut result, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut result, depth);
                result.push(letter);
            }
            ',' => {
                result.push(letter);
                newline(&mut result, depth);
            }
            ':' => result.push_str(": "),
            letter if letter.is_whitespace() => {}
            letter => result.push(letter),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead as _, BufReader, Read as _},
        net::TcpListener,
    };

    use super::*;

    const FILE: &str = r#"@host = http://localhost:5210
@base = {{host}}/api

### Fechar um pedido
# comentário
POST {{base}}/pedidos/42/fechar HTTP/1.1
Accept: application/json
X-Vazio:

{ "total": "{{valor}}" }

### Buscar
GET {{base}}/pedidos
    ?pagina=2
    &ordem=data
###
https://example.com
"#;

    #[test]
    fn reads_variables_names_headers_and_bodies() {
        let file = parse(FILE);
        assert_eq!(file.variables["base"], "{{host}}/api");
        let close = &file.requests[0];
        assert_eq!((close.name.as_str(), close.method.as_str()), ("Fechar um pedido", "POST"));
        assert_eq!(close.line, 5);
        assert_eq!(close.headers[0], ("Accept".into(), "application/json".into()));
        assert_eq!(close.body, "{ \"total\": \"{{valor}}\" }");
        assert_eq!(file.requests[1].url, "{{base}}/pedidos?pagina=2&ordem=data");
        assert_eq!(file.requests[2].method, "GET");
        assert_eq!(file.at(8), Some(close));
        assert_eq!(file.at(0), Some(close));
        assert_eq!(file.at(12).unwrap().name, "Buscar");
        assert_eq!(parse("").at(0), None);
    }

    #[test]
    fn variables_are_replaced_or_explained() {
        let file = parse(FILE);
        let search = file.resolve(&file.requests[1]).unwrap();
        assert_eq!(search.url, "http://localhost:5210/api/pedidos?pagina=2&ordem=data");
        let error = file.resolve(&file.requests[0]).unwrap_err().to_string();
        assert!(error.contains("{{valor}}"), "{error}");
        let file = parse("@a = {{b}}\n@b = {{a}}{{a}}\nGET {{a}}");
        assert!(matches!(file.resolve(&file.requests[0]), Err(HttpError::EndlessVariables)));
        let file = parse("GET file:///etc/passwd");
        assert!(matches!(file.resolve(&file.requests[0]), Err(HttpError::BadUrl)));
        assert_eq!(generated("$guid").unwrap().len(), 36);
    }

    #[test]
    fn only_this_machine_skips_the_certificate() {
        for url in ["https://localhost:7001/a", "https://127.0.0.1", "https://u:s@[::1]:80/"] {
            assert!(is_local(url), "{url}");
        }
        for url in ["https://localhost.example.com", "https://localhost@example.com/", "x"] {
            assert!(!is_local(url), "{url}");
        }
    }

    #[test]
    fn json_is_indented_without_changing_values() {
        let pretty = format_json(r#"{"total":228.00,"a":[],"b":[1,{"c":"x: \"{,}\\"}]}"#);
        assert_eq!(
            pretty,
            "{\n  \"total\": 228.00,\n  \"a\": [],\n  \"b\": [\n    1,\n    {\n      \"c\": \"x: \\\"{,}\\\\\"\n    }\n  ]\n}"
        );
        assert_eq!(format_json("<html>"), "<html>");
    }

    #[test]
    fn sends_and_reads_a_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut received, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                received.push_str(&line);
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            received.push_str(&String::from_utf8(body).unwrap());
            let answer = "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\n\
                          Content-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}";
            stream.write_all(answer.as_bytes()).unwrap();
            received
        });
        let text =
            format!("POST http://{address}/a?q=[1]\nX-Teste: \"aspas\" \\ fim\n\nolá\nmundo\n");
        let file = parse(&text);
        let response = send(&file.resolve(&file.requests[0]).unwrap()).unwrap();
        assert_eq!((response.code, response.status.as_str()), (201, "201 Created"));
        assert!(response.is_json());
        assert_eq!(response.body, "{\"ok\":true}");
        let received = server.join().unwrap();
        assert!(received.starts_with("POST /a?q=[1] HTTP/1.1"), "{received}");
        assert!(received.contains("X-Teste: \"aspas\" \\ fim\r\n"), "{received}");
        assert!(received.ends_with("olá\nmundo"), "{received}");

        let refused = parse("GET http://127.0.0.1:1/");
        assert!(matches!(send(&refused.requests[0]), Err(HttpError::Failed(_))));
    }
}
