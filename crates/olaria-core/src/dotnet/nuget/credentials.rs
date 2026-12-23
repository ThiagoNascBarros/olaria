//! Credentials of private package sources: kept in the system keyring with `secret-tool`
//! (libsecret: GNOME Keyring, KWallet), never in a `nuget.config`. `dotnet` receives them in the
//! `NuGetPackageSourceCredentials_<fonte>` variable of its own process.

use crate::support::keyring::SecretTool;
pub use crate::support::keyring::{Credential, KeyringError as CredentialError};

const SERVICE: &str = "olaria-nuget";

/// The variable `dotnet` reads for the source `name`.
pub fn variable_name(name: &str) -> String {
    let name: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    format!("NuGetPackageSourceCredentials_{name}")
}

pub fn variable_value(credential: &Credential) -> String {
    format!("Username={};Password={}", credential.username, credential.password)
}

/// `dotnet` output of a source that asked for a login.
pub fn needs_credentials(output: &str) -> bool {
    ["401", "403", "Unauthorized", "Forbidden"].iter().any(|code| output.contains(code))
}

/// The passwords of the sources in the system keyring.
#[derive(Debug, Clone, Default)]
pub struct Keyring(SecretTool);

impl Keyring {
    pub fn new(program: impl Into<std::path::PathBuf>) -> Self {
        Self(SecretTool::new(program))
    }

    pub fn store(&self, url: &str, credential: &Credential) -> Result<(), CredentialError> {
        let label = format!("Olaria NuGet {url}");
        self.0.store(&label, &[("service", SERVICE), ("source", url)], credential)
    }

    /// The credential kept for `url`, if any.
    pub fn lookup(&self, url: &str) -> Option<Credential> {
        self.0.lookup(&[("service", SERVICE), ("source", url)])
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt as _};

    use super::*;

    /// A `secret-tool` that keeps the last secret in a file beside it.
    const FAKE: &str = r#"#!/bin/sh
dir=$(dirname "$0")
case "$1" in
  store) cat > "$dir/secret"; echo "$9" > "$dir/user"; echo "$7" > "$dir/url" ;;
  search) [ "$(cat "$dir/url" 2>/dev/null)" = "$6" ] || exit 1
    echo "[/1]"; echo "attribute.username = $(cat "$dir/user")"; echo "secret = $(cat "$dir/secret")" ;;
esac
"#;

    #[test]
    fn stores_and_finds_the_credential() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("secret-tool");
        fs::write(&program, FAKE).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let keyring = Keyring::new(&program);
        let url = "https://pacotes.empresa/v3/index.json";
        assert_eq!(keyring.lookup(url), None);
        // Made up at run time, so no secret is written in the code.
        let secret = format!("teste-{}", std::process::id());
        let credential = Credential { username: "ana".into(), password: secret.clone() };
        keyring.store(url, &credential).unwrap();
        assert_eq!(keyring.lookup(url), Some(credential.clone()));
        assert_eq!(keyring.lookup("https://outra"), None);
        assert!(!format!("{credential:?}").contains(&secret));
        assert_eq!(
            variable_name("Empresa Interna"),
            "NuGetPackageSourceCredentials_Empresa_Interna"
        );
        assert_eq!(variable_value(&credential), format!("Username=ana;Password={secret}"));
    }

    #[test]
    fn a_missing_secret_tool_says_how_to_install_it() {
        let keyring = Keyring::new("/nao/existe/secret-tool");
        let error = keyring.store("u", &Credential { username: "a".into(), password: "b".into() });
        assert!(matches!(error, Err(CredentialError::Missing)));
        assert!(needs_credentials(
            "error NU1301: Response status code does not indicate success: 401 (Unauthorized)."
        ));
    }
}
