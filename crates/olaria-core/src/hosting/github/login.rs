//! Entering with an account: by a code typed in the browser (OAuth's device flow) or by a personal
//! access token. The token stays in the system keyring.

use serde::Deserialize;
use serde_json::json;

use super::{
    GitHub, GitHubError, Slug,
    client::{read, request},
};
use crate::support::keyring::{Credential, KeyringError, SecretTool};

/// The application registered on GitHub for Olaria. It is public: this way of entering has no
/// secret. Without one, only a personal token works.
const CLIENT_ID: Option<&str> = None;
/// Reading and writing pull requests, also in private repositories.
const SCOPE: &str = "repo";
const GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// Where GitHub is and where its token is kept.
#[derive(Debug, Clone)]
pub struct Site {
    pub web: String,
    pub api: String,
    pub client_id: Option<String>,
    pub keyring: SecretTool,
}

impl Default for Site {
    fn default() -> Self {
        Self {
            web: "https://github.com".into(),
            api: "https://api.github.com".into(),
            client_id: CLIENT_ID.map(str::to_owned),
            keyring: SecretTool::default(),
        }
    }
}

/// Someone who entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub login: String,
    pub github: GitHub,
}

/// What the user types in the browser.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceCode {
    device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    /// Seconds until it is no longer accepted.
    pub expires_in: u64,
    /// Seconds between one question and the next.
    #[serde(default = "five")]
    pub interval: u64,
}

fn five() -> u64 {
    5
}

impl std::fmt::Debug for DeviceCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceCode").field("user_code", &self.user_code).finish_non_exhaustive()
    }
}

/// The answer to "did they type it yet?".
#[derive(Debug)]
pub enum Polled {
    /// With how many seconds to wait, at least, before asking again.
    Waiting(u64),
    Entered(Account),
}

#[derive(Deserialize)]
struct User {
    login: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Answer {
    access_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
    interval: Option<u64>,
}

impl Site {
    fn host(&self) -> &str {
        self.web.split_once("://").map_or(self.web.as_str(), |(_, host)| host)
    }

    /// The repository of an address, if it is on this site.
    pub fn repository(&self, address: &str) -> Option<Slug> {
        Slug::from_address(address, self.host())
    }

    /// The page to create a personal token with what Olaria needs.
    pub fn token_page(&self) -> String {
        format!("{}/settings/tokens/new?scopes={SCOPE}&description=Olaria", self.web)
    }

    /// Checks a token by asking whose it is.
    pub fn enter(&self, token: &str) -> Result<Account, GitHubError> {
        let github = GitHub::new(&self.api, token);
        if github.token().is_empty() {
            return Err(GitHubError::SignedOut);
        }
        let User { login } = github.get("/user")?;
        Ok(Account { login, github })
    }

    /// Asks for a code. `None` when Olaria has no application registered.
    pub fn start_device(&self) -> Option<Result<DeviceCode, GitHubError>> {
        let client_id = self.client_id.as_ref()?;
        let body = json!({ "client_id": client_id, "scope": SCOPE });
        let request = json_request(format!("{}/login/device/code", self.web), &body);
        Some(read(&request))
    }

    pub fn poll_device(&self, code: &DeviceCode) -> Result<Polled, GitHubError> {
        let body = json!({
            "client_id": self.client_id,
            "device_code": code.device_code,
            "grant_type": GRANT,
        });
        let request = json_request(format!("{}/login/oauth/access_token", self.web), &body);
        let answer: Answer = read(&request)?;
        if let Some(token) = answer.access_token {
            return self.enter(&token).map(Polled::Entered);
        }
        let refused = |text: &str| Err(GitHubError::Refused(text.to_owned()));
        match answer.error.as_deref() {
            Some("authorization_pending") => Ok(Polled::Waiting(code.interval)),
            Some("slow_down") => Ok(Polled::Waiting(answer.interval.unwrap_or(code.interval + 5))),
            Some("expired_token") => refused("o código venceu. Peça outro."),
            Some("access_denied") => refused("o acesso foi negado no navegador."),
            error => refused(answer.error_description.as_deref().or(error).unwrap_or_default()),
        }
    }

    fn attributes(&self) -> [(&str, &str); 2] {
        [("service", "olaria-github"), ("host", self.host())]
    }

    pub fn remember(&self, account: &Account) -> Result<(), KeyringError> {
        let username = account.login.clone();
        let credential = Credential { username, password: account.github.token().to_owned() };
        self.keyring.store("Olaria GitHub", &self.attributes(), &credential)
    }

    /// The account that entered before, without checking if GitHub still accepts it.
    pub fn remembered(&self) -> Option<Account> {
        let Credential { username, password } = self.keyring.lookup(&self.attributes())?;
        Some(Account { login: username, github: GitHub::new(&self.api, password) })
    }

    pub fn forget(&self) -> Result<(), KeyringError> {
        self.keyring.clear(&self.attributes())
    }
}

fn json_request(url: String, body: &serde_json::Value) -> crate::http::Request {
    let mut request = request("POST", url, body.to_string());
    // The login pages answer as a form unless asked for plain JSON.
    request.headers.retain(|(name, _)| name != "Accept");
    request.headers.push(("Accept".to_owned(), "application/json".to_owned()));
    request
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt as _};

    use super::{super::testing::Server, *};

    fn site(server: &Server, keyring: SecretTool) -> Site {
        let (web, api) = (server.address(), server.address());
        Site { web, api, client_id: Some("olaria".into()), keyring }
    }

    #[test]
    fn enters_with_a_code_typed_in_the_browser() {
        let server = Server::start([
            (
                "POST /login/device/code",
                200,
                r#"{"device_code":"segredo","user_code":"WDJB-MJHT","expires_in":900,
                    "verification_uri":"https://github.com/login/device","interval":5}"#,
            ),
            ("POST /login/oauth/access_token", 200, r#"{"error":"authorization_pending"}"#),
            ("POST /login/oauth/access_token", 200, r#"{"error":"slow_down","interval":10}"#),
            ("POST /login/oauth/access_token", 200, r#"{"access_token":"abc"}"#),
            ("GET /user", 200, r#"{"login":"ana"}"#),
            ("POST /login/oauth/access_token", 200, r#"{"error":"access_denied"}"#),
        ]);
        let site = site(&server, SecretTool::default());
        let code = site.start_device().unwrap().unwrap();
        assert_eq!(code.user_code, "WDJB-MJHT");
        assert!(!format!("{code:?}").contains("segredo"));
        assert!(matches!(site.poll_device(&code).unwrap(), Polled::Waiting(5)));
        assert!(matches!(site.poll_device(&code).unwrap(), Polled::Waiting(10)));
        let Polled::Entered(account) = site.poll_device(&code).unwrap() else {
            panic!("não entrou");
        };
        assert_eq!(account.login, "ana");
        assert!(!format!("{account:?}").contains("abc"));
        assert!(site.poll_device(&code).unwrap_err().to_string().contains("negado"));
        let requests = server.finish();
        assert!(requests[0].contains(r#""scope":"repo""#) && requests[0].contains("olaria"));
        assert!(requests[1].contains("segredo"));
        assert!(requests[4].contains("Authorization: Bearer abc"), "{}", requests[4]);

        // Without an application registered there is no code to ask for.
        assert!(Site { client_id: None, ..site }.start_device().is_none());
    }

    #[test]
    fn a_token_is_checked_and_kept_in_the_keyring() {
        const FAKE: &str = r#"#!/bin/sh
kept="$(dirname "$0")/kept"
case "$1" in
  store) echo "attribute.username = $9" > "$kept"; echo "secret = $(cat)" >> "$kept" ;;
  search) cat "$kept" ;;
  clear) rm "$kept" ;;
esac
"#;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("secret-tool");
        fs::write(&program, FAKE).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let server = Server::start([
            ("GET /user", 401, r#"{"message":"Bad credentials"}"#),
            ("GET /user", 200, r#"{"login":"ana"}"#),
        ]);
        let site = site(&server, SecretTool::new(program));
        assert!(matches!(site.enter(" "), Err(GitHubError::SignedOut)));
        assert!(matches!(site.enter("errado"), Err(GitHubError::SignedOut)));
        // Pasted with a line break.
        let account = site.enter(" certo\n").unwrap();
        assert_eq!(site.remembered(), None);
        site.remember(&account).unwrap();
        assert_eq!(site.remembered(), Some(account));
        site.forget().unwrap();
        assert_eq!(site.remembered(), None);
        assert!(server.finish()[1].contains("Authorization: Bearer certo\r\n"));
    }
}
