//! Changes put away for later (OLARIA-058): `git stash`.

use jiff::Timestamp;

use super::{GitError, Repository, check, command, diff_arguments};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stash {
    /// Its place in the list, 0 for the last one. Changes as others come and go; the hash does not.
    pub index: usize,
    pub hash: String,
    pub time: Timestamp,
    pub branch: String,
    /// What the user wrote, or the subject of the commit it was made on.
    pub message: String,
}

/// What goes into a stash besides the changes in tracked files, and what stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StashScope {
    Tracked,
    /// The staged changes also stay in the files.
    KeepStaged,
    Untracked,
}

/// `On main: message`, or `WIP on main: 1a2b3c4 subject` when there was no message.
fn describe(text: &str) -> (String, String) {
    let (place, message) = text.split_once(": ").unwrap_or(("", text));
    let is_automatic = place.starts_with("WIP on ");
    let branch = place.strip_prefix("WIP on ").or_else(|| place.strip_prefix("On "));
    let message = match message.split_once(' ') {
        Some((_, subject)) if is_automatic => subject,
        _ => message,
    };
    (branch.unwrap_or_default().to_owned(), message.to_owned())
}

impl Repository {
    pub fn stashes(&self) -> Result<Vec<Stash>, GitError> {
        let output = self.run(["stash", "list", "-z", "--format=%H%x1f%ct%x1f%gs"])?;
        let output = String::from_utf8_lossy(&output);
        let entries = output.split('\0').filter(|entry| !entry.is_empty());
        Ok(entries
            .enumerate()
            .filter_map(|(index, entry)| {
                let mut fields = entry.splitn(3, '\u{1f}');
                let hash = fields.next()?.to_owned();
                let time = Timestamp::from_second(fields.next()?.parse().ok()?).ok()?;
                let (branch, message) = describe(fields.next()?);
                Some(Stash { index, hash, time, branch, message })
            })
            .collect())
    }

    pub fn stash(&self, message: &str, scope: StashScope) -> Result<(), GitError> {
        let mut arguments = vec!["stash", "push", "--quiet"];
        match scope {
            StashScope::Tracked => {}
            StashScope::KeepStaged => arguments.push("--keep-index"),
            StashScope::Untracked => arguments.push("--include-untracked"),
        }
        if !message.is_empty() {
            arguments.extend(["--message", message]);
        }
        let before = self.stashes()?.len();
        let mut git = command(&self.root);
        // `git stash` itself uses special paths, which `command` turns off.
        check(git.env("GIT_LITERAL_PATHSPECS", "0").args(arguments).output())?;
        // Git takes having nothing to put away as success.
        match self.stashes()?.len() > before {
            true => Ok(()),
            false => Err(GitError::Failed("Não há alterações para guardar.".into())),
        }
    }

    /// The name of a stash, if it is still where it was in the list.
    fn stash_name(&self, stash: &Stash) -> Result<String, GitError> {
        let name = format!("stash@{{{}}}", stash.index);
        match self.stashes()?.get(stash.index) {
            Some(found) if found.hash == stash.hash => Ok(name),
            _ => Err(GitError::Failed("A lista de guardados mudou. Tente outra vez.".into())),
        }
    }

    /// Brings the changes back. With `remove`, the stash goes away if there was no conflict.
    pub fn apply_stash(&self, stash: &Stash, remove: bool) -> Result<(), GitError> {
        let name = self.stash_name(stash)?;
        let command = if remove { "pop" } else { "apply" };
        let Err(error) = self.run(["stash", command, "--quiet", &name]) else { return Ok(()) };
        // What Git says about it changes with its version and language.
        if self.status()?.conflicts.is_empty() {
            return Err(error);
        }
        let advice = "Resolva em Alterações do Git. O guardado continua na lista.";
        Err(GitError::Failed(format!("Há conflitos com o que está nos arquivos. {advice}")))
    }

    pub fn drop_stash(&self, stash: &Stash) -> Result<(), GitError> {
        let name = self.stash_name(stash)?;
        self.run(["stash", "drop", "--quiet", &name]).map(drop)
    }

    pub fn stash_diff(&self, stash: &Stash) -> Result<String, GitError> {
        let mut arguments = diff_arguments(&["stash", "show", "--patch", "--include-untracked"]);
        arguments.push(stash.hash.clone().into());
        Ok(String::from_utf8_lossy(&self.run(arguments)?).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::{super::testing::Sandbox, *};

    #[test]
    fn puts_changes_away_and_brings_them_back() {
        let sandbox = Sandbox::new();
        let git = &sandbox.repository;
        sandbox.commit("a.cs", "um\n", "Início");
        assert!(git.stashes().unwrap().is_empty());
        assert!(git.stash("", StashScope::Tracked).is_err());

        sandbox.write("a.cs", "dois\n");
        git.stash("Teste do: desconto", StashScope::Tracked).unwrap();
        assert!(git.status().unwrap().changes.is_empty());
        sandbox.write("a.cs", "três\n");
        sandbox.write("novo.cs", "novo\n");
        git.stash("", StashScope::Untracked).unwrap();
        assert!(git.status().unwrap().changes.is_empty());

        let stashes = git.stashes().unwrap();
        let described: Vec<_> = stashes.iter().map(|it| (&*it.branch, &*it.message)).collect();
        assert_eq!(described, [("main", "Início"), ("main", "Teste do: desconto")]);
        let diff = git.stash_diff(&stashes[0]).unwrap();
        assert!(diff.contains("+três") && diff.contains("+novo"));

        git.drop_stash(&stashes[0]).unwrap();
        // The other one is in another place of the list now.
        assert!(git.apply_stash(&stashes[1], true).is_err());
        let stashes = git.stashes().unwrap();
        git.apply_stash(&stashes[0], false).unwrap();
        assert_eq!(git.stashes().unwrap().len(), 1);
        assert_eq!(git.status().unwrap().changes.len(), 1);
        sandbox.git(&["restore", "a.cs"]);
        git.apply_stash(&stashes[0], true).unwrap();
        assert!(git.stashes().unwrap().is_empty());
    }

    #[test]
    fn staged_changes_can_stay() {
        let sandbox = Sandbox::new();
        let git = &sandbox.repository;
        sandbox.commit("a.cs", "um\n", "Início");
        sandbox.commit("b.cs", "um\n", "B");
        sandbox.write("a.cs", "dois\n");
        sandbox.git(&["add", "a.cs"]);
        sandbox.write("b.cs", "dois\n");
        git.stash("", StashScope::KeepStaged).unwrap();
        let status = git.status().unwrap();
        assert_eq!((status.staged.len(), status.changes.len()), (1, 0));
    }

    #[test]
    fn conflicts_keep_the_stash() {
        let sandbox = Sandbox::new();
        let git = &sandbox.repository;
        sandbox.commit("a.cs", "um\n", "Início");
        sandbox.write("a.cs", "dois\n");
        git.stash("", StashScope::Tracked).unwrap();
        sandbox.commit("a.cs", "três\n", "Três");
        let stash = git.stashes().unwrap().remove(0);
        assert!(git.apply_stash(&stash, true).unwrap_err().to_string().contains("conflitos"));
        assert_eq!(git.status().unwrap().conflicts.len(), 1);
        assert_eq!(git.stashes().unwrap().len(), 1);
    }
}
