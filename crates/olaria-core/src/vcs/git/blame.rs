//! Who last changed each line of a file, and when (`git blame`).

use std::{collections::HashMap, ops::Range, path::Path};

use jiff::Timestamp;

use super::{Commit, GitError, Repository, command, with_input};

/// The commit behind each line of a text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Blame {
    commits: Vec<Commit>,
    /// Index in `commits`, by line. `None` for what no commit has yet.
    lines: Vec<Option<usize>>,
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
                    blame.commits.len() - 1
                })
            });
            continue;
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
    fn a_new_file_has_no_history() {
        let (_dir, repository) = repository();
        let file = repository.root().join("Nova.cs");
        fs::write(&file, "um\n").unwrap();
        assert_eq!(repository.blame(&file, b"um\n").unwrap(), None);
    }
}
