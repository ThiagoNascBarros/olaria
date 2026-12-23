//! What changed between two commits, two branches, or a commit and the files on disk (OLARIA-062).

use super::{Change, ChangeKind, GitError, Repository, diff_arguments, show::parse_name_status};

/// Two points of the history to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Range {
    /// A branch, a tag or a commit.
    pub from: String,
    /// `None` for the files on disk.
    pub to: Option<String>,
    /// Compares with where `to` left `from`: only what it brings.
    pub since_base: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RangeFiles {
    pub files: Vec<Change>,
    /// Commits that only `from` has.
    pub only_from: usize,
    /// Commits that only `to` has.
    pub only_to: usize,
}

/// Seven digits for a commit, the whole name for anything else.
pub fn short_revision(name: &str) -> &str {
    let is_hash = name.len() >= 40 && name.bytes().all(|it| it.is_ascii_hexdigit());
    if is_hash { &name[..7] } else { name }
}

impl Range {
    /// The names of both sides, to show.
    pub fn names(&self) -> (&str, &str) {
        (short_revision(&self.from), self.to.as_deref().map_or("arquivos locais", short_revision))
    }

    fn revisions(&self) -> Vec<String> {
        match &self.to {
            Some(to) if self.since_base => vec![format!("{}...{to}", self.from)],
            Some(to) => vec![self.from.clone(), to.clone()],
            None => vec![self.from.clone()],
        }
    }
}

impl Repository {
    pub fn range_files(&self, range: &Range) -> Result<RangeFiles, GitError> {
        let mut found = RangeFiles::default();
        if let Some(to) = &range.to {
            let both = format!("{}...{to}", range.from);
            let arguments = ["rev-list", "--left-right", "--count", "--end-of-options", &both];
            let counts = String::from_utf8_lossy(&self.run(arguments)?).into_owned();
            let mut counts = counts.split_whitespace().map(|it| it.parse().unwrap_or(0));
            found.only_from = counts.next().unwrap_or(0);
            found.only_to = counts.next().unwrap_or(0);
            let base = ["merge-base", "--end-of-options", &range.from, to];
            if range.since_base && self.run(base).is_err() {
                return Err(GitError::Failed(format!(
                    "{} e {to} não têm nenhum commit em comum.",
                    range.from
                )));
            }
        }
        let options = ["diff", "--name-status", "-z", "--find-renames", "--end-of-options"];
        let arguments = options.into_iter().map(str::to_owned).chain(range.revisions());
        found.files = parse_name_status(&self.run(arguments.chain(["--".to_owned()]))?);
        if range.to.is_none() {
            // Git leaves out what it does not track yet.
            let mut new = self.status()?.changes;
            new.retain(|change| {
                change.kind == ChangeKind::Untracked
                    && found.files.iter().all(|it| it.path != change.path)
            });
            found.files.extend(new);
            found.files.sort_by(|a, b| a.path.cmp(&b.path));
        }
        Ok(found)
    }

    /// The differences of one of the files of [`Self::range_files`].
    pub fn range_diff(&self, range: &Range, change: &Change) -> Result<String, GitError> {
        if change.kind == ChangeKind::Untracked {
            return self.diff(change, false);
        }
        let mut arguments = diff_arguments(&["diff"]);
        arguments.push("--end-of-options".into());
        arguments.extend(range.revisions().into_iter().map(Into::into));
        arguments.push("--".into());
        arguments.extend(change.original.clone().map(Into::into));
        arguments.push(change.path.clone().into());
        Ok(String::from_utf8_lossy(&self.run(arguments)?).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::{super::testing::Sandbox, *};

    fn paths(found: &RangeFiles) -> Vec<(&str, ChangeKind)> {
        found.files.iter().map(|it| (it.path.to_str().unwrap(), it.kind)).collect()
    }

    fn range(from: &str, to: Option<&str>, since_base: bool) -> Range {
        Range { from: from.into(), to: to.map(Into::into), since_base }
    }

    #[test]
    fn a_branch_shows_only_what_it_brings() {
        let sandbox = Sandbox::new();
        let git = &sandbox.repository;
        sandbox.commit("velho.cs", &"linha\n".repeat(20), "Um");
        sandbox.git(&["switch", "-qc", "frete"]);
        sandbox.git(&["mv", "velho.cs", "novo.cs"]);
        sandbox.commit("frete.cs", "frete\n", "Frete");
        sandbox.git(&["switch", "-q", "main"]);
        sandbox.commit("main.cs", "main\n", "Main");
        sandbox.commit("main.cs", "main 2\n", "Main 2");

        let brings = range("main", Some("frete"), true);
        let found = git.range_files(&brings).unwrap();
        let expected = [("frete.cs", ChangeKind::Added), ("novo.cs", ChangeKind::Renamed)];
        assert_eq!(paths(&found), expected);
        assert_eq!((found.only_from, found.only_to), (2, 1));
        let renamed = git.range_diff(&brings, &found.files[1]).unwrap();
        assert!(renamed.contains("rename from velho.cs"));

        // From one end to the other, what `main` did also counts.
        let ends = git.range_files(&range("main", Some("frete"), false)).unwrap();
        assert!(paths(&ends).contains(&("main.cs", ChangeKind::Deleted)));

        sandbox.git(&["switch", "-q", "--orphan", "solta"]);
        sandbox.commit("solta.cs", "x\n", "Solta");
        let error = git.range_files(&range("main", Some("solta"), true)).unwrap_err();
        assert!(error.to_string().contains("em comum"), "{error}");
    }

    #[test]
    fn a_commit_is_compared_with_the_disk() {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "um\n", "Um");
        sandbox.commit("b.cs", "dois\n", "Dois");
        sandbox.write("a.cs", "mudou\n");
        sandbox.write("0 novo.cs", "novo\n");
        let hash = sandbox.git(&["rev-parse", "HEAD~1"]).trim().to_owned();
        let local = range(&hash, None, false);
        let found = sandbox.repository.range_files(&local).unwrap();
        let expected = [
            ("0 novo.cs", ChangeKind::Untracked),
            ("a.cs", ChangeKind::Modified),
            ("b.cs", ChangeKind::Added),
        ];
        assert_eq!(paths(&found), expected);
        assert_eq!(local.names(), (&hash[..7], "arquivos locais"));
        for (index, text) in ["+novo", "+mudou", "+dois"].into_iter().enumerate() {
            let diff = sandbox.repository.range_diff(&local, &found.files[index]).unwrap();
            assert!(diff.contains(text), "{diff}");
        }
    }
}
