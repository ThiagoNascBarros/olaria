//! Who last changed each line of a file, and when (`git blame`).

use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
};

use jiff::Timestamp;

use super::{Commit, GitError, Repository, command, with_input};

/// The commit behind each line of a text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Blame {
    commits: Vec<Commit>,
    /// Index in `commits`, by line. `None` for what no commit has yet.
    lines: Vec<Option<usize>>,
    /// How the file was before each commit of `commits`; `None` for the one that created it.
    before: Vec<Option<Revision>>,
}

/// A file as a commit left it. Its path is from the root of the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    pub hash: String,
    pub path: PathBuf,
}

/// Lines in a row that came from the same commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameBlock<'a> {
    pub lines: Range<u32>,
    pub commit: Option<&'a Commit>,
}

/// What happened to some lines of a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    /// The commits that left something in the lines, the newest first.
    pub commits: Vec<Commit>,
    /// Some line is not in any commit yet.
    pub uncommitted: bool,
}

impl Blame {
    pub fn commits(&self) -> &[Commit] {
        &self.commits
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Lines came or went at `line` since Git answered. The new ones are in no commit.
    pub fn move_lines(&mut self, line: u32, removed: u32, added: u32) {
        let start = (line as usize).min(self.lines.len());
        let end = (start + removed as usize).min(self.lines.len());
        self.lines.splice(start..end, std::iter::repeat_n(None, added as usize));
    }

    pub fn commit_at(&self, line: u32) -> Option<&Commit> {
        self.commits.get((*self.lines.get(line as usize)?)?)
    }

    pub fn blocks(&self) -> Vec<BlameBlock<'_>> {
        let mut blocks: Vec<BlameBlock> = Vec::new();
        let mut last = None;
        for (line, index) in (0..).zip(&self.lines) {
            match blocks.last_mut().filter(|_| last == Some(index)) {
                Some(block) => block.lines.end = line + 1,
                None => {
                    let commit = index.and_then(|index| self.commits.get(index));
                    blocks.push(BlameBlock { lines: line..line + 1, commit });
                }
            }
            last = Some(index);
        }
        blocks
    }

    /// The file as it was before a commit changed it.
    pub fn before(&self, hash: &str) -> Option<&Revision> {
        let index = self.commits.iter().position(|commit| commit.hash == hash)?;
        self.before.get(index)?.as_ref()
    }

    /// From 0, for the oldest commit of the file, to 9, for the newest.
    pub fn age(&self, commit: &Commit) -> usize {
        let times = || self.commits.iter().map(|commit| commit.time.as_second());
        let (Some(oldest), Some(newest)) = (times().min(), times().max()) else { return 9 };
        match newest - oldest {
            0 => 9,
            span => ((commit.time.as_second() - oldest) * 9 / span) as usize,
        }
    }

    /// The history of these lines, starting at 0.
    pub fn history(&self, lines: Range<u32>) -> History {
        let end = (lines.end as usize).min(self.lines.len());
        let lines = self.lines.get(lines.start as usize..end).unwrap_or_default();
        let mut found: Vec<usize> = lines.iter().copied().flatten().collect();
        found.sort_unstable();
        found.dedup();
        let mut commits: Vec<Commit> =
            found.into_iter().filter_map(|index| self.commits.get(index).cloned()).collect();
        commits.sort_by_key(|commit| std::cmp::Reverse(commit.time));
        History { commits, uncommitted: lines.contains(&None) }
    }
}

impl Repository {
    /// Blames `contents`, the bytes the file would have if saved now. `None` when the last commit
    /// does not have the file.
    pub fn blame(&self, path: &Path, contents: &[u8]) -> Result<Option<Blame>, GitError> {
        if self.head_text(path)?.is_none() {
            return Ok(None);
        }
        let mut git = command(self.root());
        // Without following who ignores commits, because that is a choice of each repository.
        git.args(["blame", "--porcelain", "--contents", "-", "--"]).arg(path);
        let output = with_input(git, contents)?;
        Ok(Some(parse(&String::from_utf8_lossy(&output))))
    }
}

impl Repository {
    /// Who changed each line of a file, up to a commit.
    pub fn blame_revision(&self, revision: &Revision) -> Result<Blame, GitError> {
        let mut arguments: Vec<std::ffi::OsString> = vec!["blame".into(), "--porcelain".into()];
        arguments.extend([revision.hash.clone().into(), "--".into(), revision.path.clone().into()]);
        Ok(parse(&String::from_utf8_lossy(&self.run(arguments)?)))
    }

    /// The whole message of each commit.
    pub fn messages(&self, commits: &[Commit]) -> Result<HashMap<String, String>, GitError> {
        if commits.is_empty() {
            return Ok(HashMap::new());
        }
        let mut git = command(self.root());
        git.args(["log", "--no-walk=unsorted", "--stdin", "-z", "--format=%H%x1f%B"]);
        let hashes: Vec<_> = commits.iter().map(|commit| commit.hash.as_str()).collect();
        let output = with_input(git, hashes.join("\n").as_bytes())?;
        let output = String::from_utf8_lossy(&output);
        let messages = output.split('\0').filter_map(|record| record.split_once('\u{1f}'));
        Ok(messages.map(|(hash, text)| (hash.to_owned(), text.trim().to_owned())).collect())
    }

    pub fn revision_text(&self, revision: &Revision) -> Result<Vec<u8>, GitError> {
        let spec = format!("{}:{}", revision.hash, revision.path.to_string_lossy());
        self.run(["show", "--end-of-options", &spec])
    }
}

/// Reads `git blame --porcelain`: each line comes after a header with its commit, and the first
/// time a commit shows up it brings its details.
fn parse(output: &str) -> Blame {
    let mut blame = Blame::default();
    let mut known: HashMap<&str, Option<usize>> = HashMap::new();
    let mut current: Option<usize> = None;
    let mut in_details = false;
    for line in output.split('\n') {
        if line.starts_with('\t') {
            blame.lines.push(current);
            in_details = false;
            continue;
        }
        if !in_details {
            let Some(hash) = line.split(' ').next().filter(|hash| hash.len() >= 40) else {
                continue;
            };
            in_details = true;
            current = *known.entry(hash).or_insert_with(|| {
                // What is not committed comes with a hash of zeros.
                hash.bytes().any(|digit| digit != b'0').then(|| {
                    blame.commits.push(Commit {
                        hash: hash.to_owned(),
                        subject: String::new(),
                        author: String::new(),
                        time: Timestamp::UNIX_EPOCH,
                    });
                    blame.before.push(None);
                    blame.commits.len() - 1
                })
            });
            continue;
        }
        if let (Some(before), Some(value)) =
            (current.and_then(|index| blame.before.get_mut(index)), line.strip_prefix("previous "))
        {
            let revision = value.split_once(' ');
            *before = revision
                .map(|(hash, path)| Revision { hash: hash.to_owned(), path: unquote(path).into() });
        }
        let Some(commit) = current.and_then(|index| blame.commits.get_mut(index)) else { continue };
        let Some((key, value)) = line.split_once(' ') else { continue };
        match key {
            "author" => commit.author = value.to_owned(),
            "author-time" => {
                let seconds = value.parse().ok();
                commit.time =
                    seconds.and_then(|it| Timestamp::from_second(it).ok()).unwrap_or(commit.time);
            }
            "summary" => commit.subject = value.to_owned(),
            _ => {}
        }
    }
    blame
}

/// Git puts names with unusual characters between quotes, with their bytes in octal.
fn unquote(name: &str) -> String {
    let Some(quoted) = name.strip_prefix('"').and_then(|name| name.strip_suffix('"')) else {
        return name.to_owned();
    };
    let mut bytes = Vec::new();
    let mut rest = quoted.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        match rest.next() {
            Some(b't') => bytes.push(b'\t'),
            Some(b'n') => bytes.push(b'\n'),
            Some(digit @ b'0'..=b'3') => {
                let digits = [digit, rest.next().unwrap_or(b'0'), rest.next().unwrap_or(b'0')];
                let value = digits.iter().fold(0_u16, |all, it| all * 8 + u16::from(it & 7));
                bytes.push(value as u8);
            }
            Some(other) => bytes.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn commit(repository: &Repository, author: &str, date: &str, text: &str, message: &str) {
        fs::write(repository.root().join("Venda.cs"), text).unwrap();
        repository.stage(&["Venda.cs".into()]).unwrap();
        let author = format!("{author} <{author}@example.com>");
        repository
            .run(["commit", "-q", "-m", message, "--author", &author, "--date", date])
            .unwrap();
    }

    fn repository() -> (tempfile::TempDir, Repository) {
        let dir = tempfile::tempdir().unwrap();
        let repository = Repository::create(dir.path()).unwrap();
        for (name, value) in
            [("user.name", "Ana"), ("user.email", "ana@example.com"), ("commit.gpgsign", "false")]
        {
            repository.run(["config", name, value]).unwrap();
        }
        (dir, repository)
    }

    #[test]
    fn tells_who_changed_each_part_of_a_file() {
        let (_dir, repository) = repository();
        commit(&repository, "Ana", "2026-01-10T12:00:00Z", "um\ndois\ntrês\n", "Primeiro");
        commit(&repository, "Bia", "2026-02-10T12:00:00Z", "um\nDOIS\ntrês\n", "Segundo");
        let file = repository.root().join("Venda.cs");

        let blame = repository.blame(&file, "um\nDOIS\ntrês\n".as_bytes()).unwrap().unwrap();
        let history = blame.history(0..3);
        let told: Vec<_> =
            history.commits.iter().map(|it| (it.author.as_str(), it.subject.as_str())).collect();
        assert_eq!(told, [("Bia", "Segundo"), ("Ana", "Primeiro")]);
        assert_eq!(history.commits[0].time.to_string(), "2026-02-10T12:00:00Z");
        assert!(!history.uncommitted);
        // Only the last line, which nobody changed again.
        assert_eq!(blame.history(2..3).commits[0].author, "Ana");
        assert_eq!(blame.history(2..3).commits.len(), 1);
        assert_eq!(blame.history(7..9), History::default());
    }

    #[test]
    fn what_was_not_saved_has_no_commit() {
        let (_dir, repository) = repository();
        commit(&repository, "Ana", "2026-01-10T12:00:00Z", "um\r\ndois\r\n", "Primeiro");
        let file = repository.root().join("Venda.cs");
        let blame = repository.blame(&file, b"um\r\nnovo\r\ndois\r\n").unwrap().unwrap();
        assert!(!blame.history(0..1).uncommitted);
        assert!(blame.history(0..3).uncommitted);
        assert_eq!(blame.history(1..2), History { commits: Vec::new(), uncommitted: true });
        assert_eq!(blame.history(2..3).commits.len(), 1);
    }

    #[test]
    fn the_blame_goes_back_in_time() {
        let sandbox = super::super::testing::Sandbox::new();
        let repository = &sandbox.repository;
        let text = "um\ndois\ntrês\nquatro\n";
        sandbox.commit("Preço.cs", text, "Cria");
        sandbox.git(&["mv", "Preço.cs", "Valor.cs"]);
        sandbox.commit("Valor.cs", &text.replace("dois", "DOIS"), "Muda");
        let file = sandbox.path().join("Valor.cs");
        let edited = format!("{}cinco\n", text.replace("dois", "DOIS"));
        let blame = repository.blame(&file, edited.as_bytes()).unwrap().unwrap();
        let blocks: Vec<_> = blame
            .blocks()
            .into_iter()
            .map(|it| (it.lines, it.commit.map(|it| it.subject.as_str())))
            .collect();
        let expected =
            [(0..1, Some("Cria")), (1..2, Some("Muda")), (2..4, Some("Cria")), (4..5, None)];
        assert_eq!(blocks, expected);

        let last = blame.commit_at(1).unwrap();
        let before = blame.before(&last.hash).unwrap();
        assert_eq!(before.path, Path::new("Preço.cs"));
        assert_eq!(repository.revision_text(before).unwrap(), text.as_bytes());
        let older = repository.blame_revision(before).unwrap();
        assert_eq!(older.blocks().len(), 1);
        let messages = repository.messages(blame.commits()).unwrap();
        assert_eq!((messages.len(), messages[&last.hash].as_str()), (2, "Muda"));
        let mut moved = blame.clone();
        moved.move_lines(1, 0, 2);
        assert_eq!((moved.line_count(), moved.commit_at(1)), (7, None));
        moved.move_lines(1, 2, 0);
        assert_eq!(moved, blame);
        // The first commit has nothing before it.
        assert_eq!(older.before(&older.commit_at(0).unwrap().hash), None);
    }

    #[test]
    fn newer_commits_have_a_higher_age() {
        let (_dir, repository) = repository();
        commit(&repository, "Ana", "2026-01-01T12:00:00Z", "um\ndois\ntrês\n", "Primeiro");
        commit(&repository, "Bia", "2026-01-31T12:00:00Z", "UM\ndois\ntrês\n", "Segundo");
        commit(&repository, "Bia", "2026-02-10T12:00:00Z", "UM\nDOIS\ntrês\n", "Terceiro");
        let file = repository.root().join("Venda.cs");
        let blame = repository.blame(&file, "UM\nDOIS\ntrês\n".as_bytes()).unwrap().unwrap();
        let ages: Vec<_> = (0..3).map(|line| blame.age(blame.commit_at(line).unwrap())).collect();
        assert_eq!(ages, [6, 9, 0]);
    }

    #[test]
    fn a_new_file_has_no_history() {
        let (_dir, repository) = repository();
        let file = repository.root().join("Nova.cs");
        fs::write(&file, "um\n").unwrap();
        assert_eq!(repository.blame(&file, b"um\n").unwrap(), None);
    }
}
