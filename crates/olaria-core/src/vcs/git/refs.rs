//! Branches, remote branches and tags, each with the commit it points to.

use super::{GitError, Repository};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct References {
    pub local: Vec<LocalBranch>,
    pub remote: Vec<RemoteBranch>,
    pub tags: Vec<Tag>,
    /// The names of the servers, even the ones nothing was read from yet.
    pub remotes: Vec<String>,
    /// The commit that is checked out; `None` before the first one.
    pub head: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalBranch {
    pub name: String,
    pub hash: String,
    pub is_current: bool,
    /// With the name of the server, as in `origin/main`.
    pub upstream: Option<String>,
    /// Its branch on the server was deleted.
    pub upstream_gone: bool,
    /// Commits that only exist here.
    pub ahead: usize,
    /// Commits that only exist on the server.
    pub behind: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteBranch {
    pub remote: String,
    /// Without the name of the server.
    pub name: String,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    /// The commit, even when the tag has a message of its own.
    pub hash: String,
}

impl RemoteBranch {
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.remote, self.name)
    }
}

impl References {
    pub fn current(&self) -> Option<&LocalBranch> {
        self.local.iter().find(|branch| branch.is_current)
    }
}

const FORMAT: &str = "--format=%(HEAD)%00%(refname)%00%(symref)%00%(objectname)%00%(*objectname)\
                      %00%(upstream:short)%00%(upstream:track,nobracket)";

impl Repository {
    pub fn references(&self) -> Result<References, GitError> {
        let kinds = ["refs/heads", "refs/remotes", "refs/tags"];
        let output = self.run(["for-each-ref", FORMAT].into_iter().chain(kinds))?;
        // The name of a server may have a slash, so it does not end at the first one.
        let remotes = self.run(["remote"])?;
        let remotes = String::from_utf8_lossy(&remotes);
        let mut references = parse(&String::from_utf8_lossy(&output), &remotes);
        references.remotes = remotes.lines().map(str::to_owned).collect();
        references.head = self.head()?;
        Ok(references)
    }

    /// The commit that is checked out; `None` before the first one.
    pub fn head(&self) -> Result<Option<String>, GitError> {
        match self.run(["rev-parse", "--verify", "--quiet", "HEAD"]) {
            Ok(hash) => Ok(Some(String::from_utf8_lossy(&hash).trim().to_owned())),
            // Quiet: there is nothing to say when there are no commits.
            Err(GitError::Failed(text)) if text.is_empty() => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Changes whenever a branch, a tag or what is checked out does. Cheaper than reading them,
    /// because it does not compare each branch with its server.
    pub fn references_state(&self) -> Result<String, GitError> {
        let format = "--format=%(HEAD)%(objectname)%(refname)%(upstream)";
        let kinds = ["refs/heads", "refs/remotes", "refs/tags"];
        let output = self.run(["for-each-ref", format].into_iter().chain(kinds))?;
        let head = self.head()?.unwrap_or_default();
        Ok(format!("{head}\n{}", String::from_utf8_lossy(&output)))
    }
}

fn parse(text: &str, remotes: &str) -> References {
    let mut references = References::default();
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\0').collect();
        let [head, name, symref, object, peeled, upstream, track] = fields[..] else { continue };
        let hash = if peeled.is_empty() { object } else { peeled }.to_owned();
        if let Some(name) = name.strip_prefix("refs/heads/") {
            let count = |what: &str| {
                let part = track.split(", ").find_map(|part| part.strip_prefix(what));
                part.and_then(|count| count.trim().parse().ok()).unwrap_or(0)
            };
            references.local.push(LocalBranch {
                name: name.to_owned(),
                hash,
                is_current: head == "*",
                upstream: Some(upstream.to_owned()).filter(|name| !name.is_empty()),
                upstream_gone: track == "gone",
                ahead: count("ahead"),
                behind: count("behind"),
            });
        } else if let Some(name) = name.strip_prefix("refs/tags/") {
            references.tags.push(Tag { name: name.to_owned(), hash });
        } else if let Some(name) = name.strip_prefix("refs/remotes/")
            // `origin/HEAD` is just an alias for another one.
            && symref.is_empty()
        {
            let known = remotes.lines().filter_map(|remote| {
                let rest = name.strip_prefix(remote)?.strip_prefix('/')?;
                Some((remote, rest))
            });
            let longest = known.max_by_key(|(remote, _)| remote.len());
            if let Some((remote, name)) = longest.or_else(|| name.split_once('/')) {
                let (remote, name) = (remote.to_owned(), name.to_owned());
                references.remote.push(RemoteBranch { remote, name, hash });
            }
        }
    }
    references
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sandbox;
    use super::*;

    #[test]
    fn tells_how_far_each_branch_is_from_its_server() {
        let sandbox = Sandbox::new();
        assert_eq!(sandbox.repository.references().unwrap(), References::default());
        sandbox.commit("a.cs", "um\n", "Um");
        let _server = sandbox.with_server();
        let state = sandbox.repository.references_state().unwrap();
        assert_eq!(state, sandbox.repository.references_state().unwrap());
        sandbox.commit("a.cs", "dois\n", "Dois");
        assert_ne!(state, sandbox.repository.references_state().unwrap());
        sandbox.git(&["switch", "-q", "-c", "feature/x", "HEAD~1"]);
        sandbox.git(&["tag", "v1"]);
        sandbox.git(&["tag", "-m", "Com mensagem", "v2"]);

        let references = sandbox.repository.references().unwrap();
        let names: Vec<_> = references.local.iter().map(|branch| branch.name.as_str()).collect();
        assert_eq!(names, ["feature/x", "main"]);
        assert_eq!(references.current().unwrap().name, "feature/x");
        let main = &references.local[1];
        assert_eq!((main.ahead, main.behind, main.upstream_gone), (1, 0, false));
        assert_eq!(main.upstream.as_deref(), Some("origin/main"));
        assert_eq!(references.remote[0].full_name(), "origin/main");
        // The tag with a message points to the same commit.
        assert_eq!(references.tags[0].hash, references.tags[1].hash);
        assert_eq!(references.head.as_ref(), Some(&references.local[0].hash));
    }

    #[test]
    fn reads_what_only_a_server_can_cause() {
        let line = |name: &str, track: &str| {
            format!(" \0refs/heads/{name}\0\0a1\0\0origin/{name}\0{track}\n")
        };
        let mut text = line("a", "ahead 2, behind 13") + &line("b", "gone");
        text += " \0refs/remotes/origin/HEAD\0refs/remotes/origin/a\0a1\0\0\0\n";
        text += " \0refs/remotes/ana/casa/x/y\0\0a1\0\0\0\n";
        let references = parse(&text, "ana\nana/casa\norigin\n");
        assert_eq!((references.local[0].ahead, references.local[0].behind), (2, 13));
        assert!(references.local[1].upstream_gone);
        assert_eq!(references.remote.len(), 1);
        assert_eq!(references.remote[0].remote, "ana/casa");
        assert_eq!(references.remote[0].name, "x/y");
    }
}
