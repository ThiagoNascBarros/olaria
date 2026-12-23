//! Remotes and the parts of the configuration the settings page shows.

use std::path::Path;

use super::{GitError, Repository, check, command};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub fetch: String,
    /// `None` when it is the same as the one to fetch.
    pub push: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Configuration {
    pub remotes: Vec<Remote>,
    /// The program that keeps the passwords.
    pub credential_helper: Option<String>,
}

fn parse(output: &str) -> Configuration {
    let mut found = Configuration::default();
    for entry in output.split_terminator('\0') {
        let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
        if key == "credential.helper" {
            // An empty value discards the ones before it.
            found.credential_helper = (!value.is_empty()).then(|| value.to_owned());
            continue;
        }
        let Some((name, kind)) = key.strip_prefix("remote.").and_then(|it| it.rsplit_once('.'))
        else {
            continue;
        };
        let index = found.remotes.iter().position(|it| it.name == name).unwrap_or_else(|| {
            found.remotes.push(Remote { name: name.to_owned(), ..Remote::default() });
            found.remotes.len() - 1
        });
        let Some(remote) = found.remotes.get_mut(index) else { continue };
        match kind {
            // With more than one address, Git fetches from the first.
            "url" if remote.fetch.is_empty() => remote.fetch = value.to_owned(),
            "pushurl" if remote.push.is_none() => remote.push = Some(value.to_owned()),
            _ => {}
        }
    }
    found
}

/// Why an address cannot be used, if that can be told without connecting.
pub fn check_address(address: &str) -> Result<(), &'static str> {
    let address = address.trim();
    if address.is_empty() {
        return Err("Informe o endereço do repositório.");
    }
    let wrong = Err("Use um endereço https://, ssh://, usuario@servidor:pasta ou uma pasta.");
    if address.starts_with('-') || address.contains(char::is_whitespace) {
        return wrong;
    }
    if let Some((scheme, rest)) = address.split_once("://") {
        let known = ["https", "http", "ssh", "git", "file"].contains(&scheme);
        return if known && !rest.trim_matches('/').is_empty() { Ok(()) } else { wrong };
    }
    // `ext::sh -c ...` and the like would run a program.
    let is_scp = address.split_once(':').is_some_and(|(host, path)| {
        !host.is_empty() && !host.contains('/') && !path.is_empty() && !path.starts_with(':')
    });
    if is_scp || Path::new(address).is_absolute() { Ok(()) } else { wrong }
}

/// Name of the folder for a clone, like `git clone` picks.
pub fn name_from_address(address: &str) -> Option<&str> {
    let address = address.trim().trim_end_matches('/');
    let name = address.rsplit(['/', ':']).next()?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    (check_address(address).is_ok() && !["", ".", ".."].contains(&name)).then_some(name)
}

impl Repository {
    pub fn configuration(&self) -> Result<Configuration, GitError> {
        let keys = r"^(remote\..*\.(url|pushurl)|credential\.helper)$";
        let arguments = ["config", "--null", "--get-regexp", keys];
        let output = command(&self.root).args(arguments).output();
        // Exits with 1 when there is nothing.
        if output.as_ref().is_ok_and(|output| output.status.code() == Some(1)) {
            return Ok(Configuration::default());
        }
        Ok(parse(&String::from_utf8_lossy(&check(output)?)))
    }

    /// The remote to send a new branch to.
    pub(super) fn main_remote(&self) -> Result<String, GitError> {
        let remotes = self.configuration()?.remotes;
        let origin = remotes.iter().find(|it| it.name == "origin").or(remotes.first());
        origin.map(|it| it.name.clone()).ok_or_else(|| {
            let advice = "Adicione um em Git › Configurações do Git.";
            GitError::Failed(format!("Este repositório não tem um remoto. {advice}"))
        })
    }

    pub fn add_remote(&self, remote: &Remote) -> Result<(), GitError> {
        self.check_remote(remote)?;
        self.run(["remote", "add", "--", &remote.name, remote.fetch.trim()])?;
        self.set_push_address(remote)
    }

    /// Changes the remote `name` into `remote`.
    pub fn edit_remote(&self, name: &str, remote: &Remote) -> Result<(), GitError> {
        self.check_remote(remote)?;
        if name != remote.name {
            self.run(["remote", "rename", "--", name, &remote.name])?;
        }
        self.run(["remote", "set-url", "--", &remote.name, remote.fetch.trim()])?;
        self.set_push_address(remote)
    }

    pub fn remove_remote(&self, name: &str) -> Result<(), GitError> {
        self.run(["remote", "remove", "--", name]).map(drop)
    }

    fn check_remote(&self, remote: &Remote) -> Result<(), GitError> {
        let name = &remote.name;
        let reference = format!("refs/remotes/{name}/x");
        if name.starts_with('-') || self.run(["check-ref-format", &reference]).is_err() {
            return Err(GitError::Failed(format!("“{name}” não serve como nome de remoto.")));
        }
        let addresses = [Some(&remote.fetch), remote.push.as_ref()];
        for address in addresses.into_iter().flatten() {
            check_address(address).map_err(|error| GitError::Failed(error.into()))?;
        }
        Ok(())
    }

    fn set_push_address(&self, remote: &Remote) -> Result<(), GitError> {
        let key = format!("remote.{}.pushurl", remote.name);
        match &remote.push {
            Some(push) => {
                self.run(["config", "--local", "--replace-all", &key, push.trim()]).map(drop)
            }
            None => {
                let output =
                    command(&self.root).args(["config", "--local", "--unset-all", &key]).output();
                // Exits with 5 when there was none.
                match output {
                    Ok(output) if output.status.code() == Some(5) => Ok(()),
                    output => check(output).map(drop),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::testing::Sandbox, *};

    fn remote(name: &str, fetch: &str, push: Option<&str>) -> Remote {
        Remote { name: name.into(), fetch: fetch.into(), push: push.map(Into::into) }
    }

    #[test]
    fn remotes_are_added_edited_and_removed() {
        let sandbox = Sandbox::new();
        let git = &sandbox.repository;
        assert!(git.configuration().unwrap().remotes.is_empty());
        assert!(git.main_remote().is_err());

        let first = remote("casa.minha", "git@github.com:ana/loja.git", None);
        git.add_remote(&first).unwrap();
        assert_eq!(git.configuration().unwrap().remotes, [first]);
        assert_eq!(git.main_remote().unwrap(), "casa.minha");
        let edited = remote("origin", "https://github.com/ana/loja.git", Some("/srv/loja.git"));
        git.edit_remote("casa.minha", &edited).unwrap();
        assert_eq!(git.configuration().unwrap().remotes, std::slice::from_ref(&edited));
        let edited = Remote { push: None, ..edited };
        git.edit_remote("origin", &edited).unwrap();
        assert_eq!(git.configuration().unwrap().remotes, [edited]);

        assert!(git.add_remote(&remote("a b", "/x", None)).is_err());
        assert!(git.add_remote(&remote("-x", "/x", None)).is_err());
        assert!(git.add_remote(&remote("x", "ext::sh -c id", None)).is_err());
        git.remove_remote("origin").unwrap();
        assert!(git.configuration().unwrap().remotes.is_empty());
    }

    #[test]
    fn the_last_credential_helper_counts() {
        let read = |text: &str| parse(text).credential_helper;
        assert_eq!(read("credential.helper\nlibsecret\0").as_deref(), Some("libsecret"));
        assert_eq!(read("credential.helper\ncache\0credential.helper\n\0"), None);
    }

    #[test]
    fn addresses_are_checked_and_name_the_folder() {
        for (address, name) in [
            ("https://github.com/ana/loja.git", "loja"),
            ("https://github.com/ana/loja/", "loja"),
            ("git@github.com:ana/loja.git", "loja"),
            ("servidor:loja.git", "loja"),
            ("ssh://git@servidor:2222/x/Loja.Web", "Loja.Web"),
            ("/srv/git/loja.git", "loja"),
            ("file:///srv/loja", "loja"),
        ] {
            assert_eq!(name_from_address(address), Some(name), "{address}");
        }
        for address in
            ["", "loja", "--upload-pack=x", "ext::sh -c id", "https://", "ftp://x/y", "a b:c"]
        {
            assert!(check_address(address).is_err(), "{address}");
        }
    }
}
