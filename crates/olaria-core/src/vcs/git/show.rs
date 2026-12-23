//! What a commit is and what it changed.

use std::path::PathBuf;

use jiff::Timestamp;

use super::{Change, ChangeKind, Commit, GitError, Repository, diff_arguments};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitDetails {
    pub commit: Commit,
    pub parents: Vec<String>,
    pub author_email: String,
    pub committer: String,
    pub committed: Timestamp,
    /// The whole message, with the subject.
    pub message: String,
    /// Compared with the first parent.
    pub files: Vec<Change>,
}

impl Repository {
    pub fn commit_details(&self, hash: &str) -> Result<CommitDetails, GitError> {
        let format = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%cn%x1f%ct%x1f%s%x1f%B";
        let output = self.run(["show", "--no-patch", format, "--end-of-options", hash])?;
        let mut details = parse(&String::from_utf8_lossy(&output))
            .ok_or_else(|| GitError::Failed(format!("Não foi possível ler o commit {hash}.")))?;
        let files = self.run([
            "show",
            "--format=",
            "--name-status",
            "-z",
            "--find-renames",
            "--diff-merges=first-parent",
            "--end-of-options",
            hash,
        ])?;
        details.files = parse_name_status(&files);
        Ok(details)
    }

    /// What a commit changed in one file.
    pub fn commit_file_diff(&self, hash: &str, change: &Change) -> Result<String, GitError> {
        let mut arguments = diff_arguments(&["show", "--format=", "--diff-merges=first-parent"]);
        arguments.extend(["--end-of-options".into(), hash.into(), "--".into()]);
        arguments.extend(change.original.clone().map(Into::into));
        arguments.push(change.path.clone().into());
        Ok(String::from_utf8_lossy(&self.run(arguments)?).into_owned())
    }
}

fn parse(text: &str) -> Option<CommitDetails> {
    let mut fields = text.splitn(9, '\u{1f}');
    let hash = fields.next()?.to_owned();
    let parents = fields.next()?.split_whitespace().map(str::to_owned).collect();
    let (author, author_email) = (fields.next()?.to_owned(), fields.next()?.to_owned());
    let time = Timestamp::from_second(fields.next()?.parse().ok()?).ok()?;
    let committer = fields.next()?.to_owned();
    let committed = Timestamp::from_second(fields.next()?.parse().ok()?).ok()?;
    let subject = fields.next()?.to_owned();
    let message = fields.next()?.trim().to_owned();
    let commit = Commit { hash, subject, author, time };
    let files = Vec::new();
    Some(CommitDetails { commit, parents, author_email, committer, committed, message, files })
}

/// Reads `--name-status -z`: a letter, then one path, or two for a rename.
pub(super) fn parse_name_status(output: &[u8]) -> Vec<Change> {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt as _};
    let path = |bytes: &[u8]| PathBuf::from(OsString::from_vec(bytes.to_vec()));
    let mut fields = output.split(|byte| *byte == 0).filter(|field| !field.is_empty());
    let mut changes = Vec::new();
    while let (Some(state), Some(first)) = (fields.next(), fields.next()) {
        let (kind, has_two) = match state.first() {
            Some(b'A') => (ChangeKind::Added, false),
            Some(b'D') => (ChangeKind::Deleted, false),
            Some(b'R') => (ChangeKind::Renamed, true),
            // A copy leaves the original where it was.
            Some(b'C') => (ChangeKind::Added, true),
            _ => (ChangeKind::Modified, false),
        };
        let second = if has_two { fields.next() } else { None };
        let original = second.filter(|_| kind == ChangeKind::Renamed).map(|_| path(first));
        changes.push(Change { path: path(second.unwrap_or(first)), original, kind });
    }
    changes
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::testing::Sandbox;
    use super::*;

    #[test]
    fn shows_the_files_and_the_diff_of_each_one() {
        let sandbox = Sandbox::new();
        sandbox.write("fica.cs", "um\n");
        sandbox.write("some.cs", "tchau\n");
        sandbox.write("antigo nome.cs", &"linha\n".repeat(20));
        sandbox.git(&["add", "."]);
        sandbox.git(&["commit", "-q", "-m", "Início"]);
        sandbox.write("fica.cs", "dois\n");
        sandbox.write("nova/ação.cs", "nova\n");
        sandbox.git(&["rm", "-q", "some.cs"]);
        sandbox.git(&["mv", "antigo nome.cs", "novo nome.cs"]);
        sandbox.git(&["add", "."]);
        sandbox.git(&["commit", "-q", "-m", "Assunto\n\nCorpo com\nduas linhas"]);

        let details = sandbox.repository.commit_details("HEAD").unwrap();
        assert_eq!(details.message, "Assunto\n\nCorpo com\nduas linhas");
        assert_eq!(details.commit.subject, "Assunto");
        assert_eq!((details.committer.as_str(), details.parents.len()), ("Ana", 1));
        let mut files: Vec<_> =
            details.files.iter().map(|it| (it.path.to_str().unwrap(), it.kind)).collect();
        files.sort_by_key(|(name, _)| *name);
        assert_eq!(
            files,
            [
                ("fica.cs", ChangeKind::Modified),
                ("nova/ação.cs", ChangeKind::Added),
                ("novo nome.cs", ChangeKind::Renamed),
                ("some.cs", ChangeKind::Deleted),
            ]
        );
        let renamed = details.files.iter().find(|it| it.kind == ChangeKind::Renamed).unwrap();
        assert_eq!(renamed.original.as_deref(), Some(Path::new("antigo nome.cs")));
        let diff = sandbox.repository.commit_file_diff("HEAD", renamed).unwrap();
        assert!(diff.contains("rename from") && !diff.contains("dois"), "{diff}");
        // The first commit has no parent to compare with.
        let first = sandbox.repository.commit_details("HEAD~1").unwrap();
        assert_eq!((first.files.len(), first.parents.len()), (3, 0));
    }

    #[test]
    fn a_merge_shows_what_it_brought() {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "um\n", "Início");
        sandbox.git(&["switch", "-q", "-c", "x"]);
        sandbox.commit("b.cs", "um\n", "B");
        sandbox.git(&["switch", "-q", "main"]);
        sandbox.commit("a.cs", "dois\n", "A");
        sandbox.git(&["merge", "-q", "--no-ff", "-m", "Junta", "x"]);
        let details = sandbox.repository.commit_details("HEAD").unwrap();
        assert_eq!(details.parents.len(), 2);
        assert_eq!(details.files.len(), 1);
        assert_eq!(details.files[0].path, Path::new("b.cs"));
    }
}
