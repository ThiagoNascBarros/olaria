//! Pull requests of GitHub (OLARIA-063), through its REST API.

mod client;
mod login;
mod patch;
mod pulls;
#[cfg(test)]
mod testing;

pub use client::{GitHub, GitHubError};
pub use login::{Account, DeviceCode, Polled, Site};
pub use pulls::{
    Event, EventKind, FileChange, LinePlace, NewPull, Pull, PullDetails, Side, Thread,
    ThreadComment,
};

/// `owner/name` of a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slug {
    pub owner: String,
    pub name: String,
}

impl std::fmt::Display for Slug {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

impl Slug {
    /// The repository an address of Git leads to, if it is on `host`, as in `github.com`.
    pub fn from_address(address: &str, host: &str) -> Option<Self> {
        let address = address.trim();
        let (server, path) = match address.split_once("://") {
            Some((_, rest)) => rest.split_once('/')?,
            // `git@github.com:ana/loja.git`
            None => address.split_once(':')?,
        };
        let server = server.rsplit('@').next()?;
        // `ssh://git@github.com:22` is the same place; a server of this machine has its port.
        let bare = server.split(':').next()?;
        let found = if server.eq_ignore_ascii_case(host) { server } else { bare };
        if !found.eq_ignore_ascii_case(host) {
            return None;
        }
        let path = path.trim_matches('/');
        let (owner, name) = path.split_once('/')?;
        let name = name.strip_suffix(".git").unwrap_or(name);
        let is_valid = |part: &str| {
            !part.is_empty()
                && ![".", ".."].contains(&part)
                && part.bytes().all(|it| it.is_ascii_alphanumeric() || b"-_.".contains(&it))
        };
        (is_valid(owner) && is_valid(name))
            .then(|| Self { owner: owner.to_owned(), name: name.to_owned() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_repository_of_an_address() {
        let slug = |address| Slug::from_address(address, "github.com").map(|it| it.to_string());
        for address in [
            "https://github.com/ana/loja.git",
            "https://ana@GitHub.com/ana/loja",
            "git@github.com:ana/loja.git",
            "ssh://git@github.com/ana/loja.git",
            "ssh://git@github.com:22/ana/loja.git/",
        ] {
            assert_eq!(slug(address).as_deref(), Some("ana/loja"), "{address}");
        }
        for address in [
            "https://gitlab.com/ana/loja.git",
            "https://github.com.exemplo.com/ana/loja",
            "https://exemplo.com/github.com/loja",
            "https://github.com/ana",
            "https://github.com/ana/loja/x",
            "https://github.com/ana/lo%2Fja",
            "/srv/loja.git",
            "",
        ] {
            assert_eq!(slug(address), None, "{address}");
        }
        let number = Slug::from_address("https://github.com/123/456", "github.com");
        assert_eq!(number.map(|it| it.to_string()).as_deref(), Some("123/456"));
        let local = Slug::from_address("http://127.0.0.1:8080/ana/loja", "127.0.0.1:8080");
        assert_eq!(local.map(|it| it.to_string()).as_deref(), Some("ana/loja"));
    }
}
