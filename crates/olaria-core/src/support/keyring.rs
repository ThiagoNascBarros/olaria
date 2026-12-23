//! The system keyring (libsecret: GNOME Keyring, KWallet) through `secret-tool`.

use std::{
    io::Write as _,
    path::PathBuf,
    process::{Command, Stdio},
};

#[derive(Debug, thiserror::Error)]
pub enum KeyringError {
    #[error(
        "O secret-tool não está instalado. Instale o pacote libsecret-tools para guardar a senha no chaveiro."
    )]
    Missing,
    #[error("O chaveiro recusou a senha: {0}")]
    Refused(String),
}

/// Who a secret belongs to, and the secret.
#[derive(Clone, PartialEq, Eq)]
pub struct Credential {
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credential").field("username", &self.username).finish_non_exhaustive()
    }
}

/// The attributes that find a secret.
pub type Attributes<'a> = [(&'a str, &'a str)];

fn flat<'a>(attributes: &Attributes<'a>) -> impl Iterator<Item = &'a str> {
    attributes.iter().flat_map(|(name, value)| [*name, *value])
}

#[derive(Debug, Clone)]
pub struct SecretTool {
    program: PathBuf,
}

impl Default for SecretTool {
    fn default() -> Self {
        Self::new("secret-tool")
    }
}

impl SecretTool {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self { program: program.into() }
    }

    pub fn store(
        &self,
        label: &str,
        attributes: &Attributes,
        credential: &Credential,
    ) -> Result<(), KeyringError> {
        let refused = |error: std::io::Error| KeyringError::Refused(error.to_string());
        let mut child = Command::new(&self.program)
            .args(["store", "--label", label])
            .args(flat(attributes))
            .args(["username", &credential.username])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| KeyringError::Missing)?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(credential.password.as_bytes()).map_err(refused)?;
        }
        let output = child.wait_with_output().map_err(refused)?;
        match output.status.success() {
            true => Ok(()),
            false => {
                let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                Err(KeyringError::Refused(error))
            }
        }
    }

    pub fn lookup(&self, attributes: &Attributes) -> Option<Credential> {
        let output = Command::new(&self.program)
            .args(["search", "--unlock"])
            .args(flat(attributes))
            .stdin(Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())?;
        // `search` writes the attributes and the secret as "name = value" lines.
        let text = String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr);
        let value = |key: &str| {
            text.lines().find_map(|line| {
                let (name, value) = line.split_once(" = ")?;
                (name.trim() == key).then(|| value.to_owned())
            })
        };
        Some(Credential { username: value("attribute.username")?, password: value("secret")? })
    }

    /// Forgets every secret with these attributes.
    pub fn clear(&self, attributes: &Attributes) -> Result<(), KeyringError> {
        let clearing = Command::new(&self.program)
            .arg("clear")
            .args(flat(attributes))
            .stdin(Stdio::null())
            .output();
        // It also fails when there was nothing to forget.
        clearing.map(drop).map_err(|_| KeyringError::Missing)
    }
}
