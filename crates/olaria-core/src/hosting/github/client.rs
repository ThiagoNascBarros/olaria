//! Requests to the API, with the errors explained.

use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::http::{self, HttpError, Request, Response};

/// Items in each page, the most GitHub gives.
const PAGE: usize = 100;
/// Pages read at most: more than this nobody reads through.
const PAGES: usize = 10;

#[derive(Debug, thiserror::Error)]
pub enum GitHubError {
    #[error("O GitHub não aceitou o acesso. Entre de novo.")]
    SignedOut,
    #[error("O GitHub não encontrou isto, ou a sua conta não tem acesso.")]
    NotFound,
    #[error("O limite de pedidos ao GitHub acabou. Tente de novo mais tarde.")]
    Limited,
    #[error("O GitHub recusou: {0}")]
    Refused(String),
    #[error("Não foi possível falar com o GitHub: {0}")]
    Connection(#[from] HttpError),
    #[error("O GitHub respondeu algo que a Olaria não entende: {0}")]
    Unexpected(#[from] serde_json::Error),
}

/// Access to the API as someone.
#[derive(Clone, PartialEq, Eq)]
pub struct GitHub {
    api: String,
    token: String,
}

impl std::fmt::Debug for GitHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHub").field("api", &self.api).finish_non_exhaustive()
    }
}

pub(super) fn request(method: &str, url: String, body: String) -> Request {
    let mut headers = vec![
        ("Accept".to_owned(), "application/vnd.github+json".to_owned()),
        ("User-Agent".to_owned(), "Olaria".to_owned()),
    ];
    if !body.is_empty() {
        headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
    }
    Request { name: String::new(), line: 0, method: method.to_owned(), url, headers, body }
}

/// Why GitHub did not do it.
fn failure(response: &Response) -> GitHubError {
    let is_out = response.headers.lines().any(|line| {
        let line = line.to_ascii_lowercase();
        line.split_once(':').is_some_and(|(name, value)| match name {
            "x-ratelimit-remaining" => value.trim() == "0",
            "retry-after" => true,
            _ => false,
        })
    });
    match response.code {
        401 => return GitHubError::SignedOut,
        403 | 429 if is_out => return GitHubError::Limited,
        404 => return GitHubError::NotFound,
        _ => {}
    }
    let body: Value = serde_json::from_str(&response.body).unwrap_or_default();
    let message = body["message"].as_str().unwrap_or(&response.status);
    // What is wrong with each field says more than "Validation Failed".
    let details = body["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|error| error["message"].as_str().or(error.as_str()).map(str::to_owned));
    let details: Vec<_> = details.collect();
    GitHubError::Refused(match details.is_empty() {
        true => message.to_owned(),
        false => details.join(" "),
    })
}

pub(super) fn read<T: DeserializeOwned>(request: &Request) -> Result<T, GitHubError> {
    let response = http::send(request)?;
    match response.code {
        200..=299 => Ok(serde_json::from_str(&response.body)?),
        _ => Err(failure(&response)),
    }
}

impl GitHub {
    pub fn new(api: impl Into<String>, token: impl Into<String>) -> Self {
        // A line break would start another header.
        let token = token.into().split_whitespace().collect();
        Self { api: api.into(), token }
    }

    pub(super) fn token(&self) -> &str {
        &self.token
    }

    fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: String,
    ) -> Result<T, GitHubError> {
        let mut request = request(method, format!("{}{path}", self.api), body);
        let authorization = format!("Bearer {}", self.token);
        request.headers.push(("Authorization".to_owned(), authorization));
        request.headers.push(("X-GitHub-Api-Version".to_owned(), "2022-11-28".to_owned()));
        read(&request)
    }

    pub(super) fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, GitHubError> {
        self.call("GET", path, String::new())
    }

    pub(super) fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &Value,
    ) -> Result<T, GitHubError> {
        self.call("POST", path, body.to_string())
    }

    /// Every item of a list, which comes in pages.
    pub(super) fn list<T: DeserializeOwned>(&self, path: &str) -> Result<Vec<T>, GitHubError> {
        let separator = if path.contains('?') { '&' } else { '?' };
        let mut items = Vec::new();
        for page in 1..=PAGES {
            let path = format!("{path}{separator}per_page={PAGE}&page={page}");
            let found: Vec<T> = self.get(&path)?;
            let is_last = found.len() < PAGE;
            items.extend(found);
            if is_last {
                break;
            }
        }
        Ok(items)
    }
}
