//! The history as the repository window shows it: pages of commits with their parents, and the
//! search through all of it.

use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
};

use jiff::Timestamp;

use super::{Change, Commit, GitError, Repository, show::parse_name_status};

/// Which commits to list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum LogScope {
    /// What is checked out.
    #[default]
    Head,
    /// Every branch, here and on the servers, and every tag.
    All,
    /// A branch or a tag, with its full name, such as `refs/heads/main`.
    Reference(String),
    /// What the second has and the first does not.
    Between(String, String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogQuery {
    pub scope: LogScope,
    /// Follows only the first parent of merges: the history of the branch itself.
    pub first_parent: bool,
    /// Only what changed this file, also with the names it had before, or something in this folder.
    pub path: Option<PathBuf>,
    /// Only what changed these lines of the file, counted from 1 in the last commit.
    pub lines: Option<Range<u32>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub commit: Commit,
    pub parents: Vec<String>,
    /// What it did to the file, when the history is of one file.
    pub file: Option<Change>,
}

/// A commit found by the search, and where it is in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogMatch {
    pub index: usize,
    pub hash: String,
}

impl LogQuery {
    fn arguments(&self) -> Vec<String> {
        let mut arguments = vec!["log".to_owned(), "--topo-order".into(), "-z".into()];
        if self.first_parent {
            arguments.push("--first-parent".into());
        }
        match (&self.path, &self.lines) {
            (Some(path), Some(lines)) => {
                let (from, to) = (lines.start, lines.end.saturating_sub(1).max(lines.start));
                // Without the patch of each commit, which would come along.
                arguments.push("--no-patch".into());
                arguments.push(format!("-L{from},{to}:{}", path.display()));
            }
            (Some(_), None) => arguments.push("--follow".into()),
            (None, _) => {}
        }
        arguments
    }

    /// `-L` already names the file.
    fn paths(&self) -> Vec<String> {
        let path = self.path.as_ref().filter(|_| self.lines.is_none());
        // An empty path is the root.
        let path = path.map(|path| Path::new(".").join(path).to_string_lossy().into_owned());
        std::iter::once("--".to_owned()).chain(path).collect()
    }

    fn revisions(&self) -> Vec<String> {
        match &self.scope {
            LogScope::Head => vec!["HEAD".into()],
            // Not `--all`, which would bring the stashes too.
            LogScope::All => {
                ["--branches", "--remotes", "--tags", "HEAD"].map(str::to_owned).to_vec()
            }
            LogScope::Reference(name) => vec!["--end-of-options".into(), name.clone()],
            LogScope::Between(from, to) => {
                vec!["--end-of-options".into(), format!("{from}..{to}")]
            }
        }
    }
}

impl Repository {
    /// One page of the history, children before parents.
    pub fn log_page(
        &self,
        query: &LogQuery,
        skip: usize,
        limit: usize,
    ) -> Result<Vec<LogEntry>, GitError> {
        let mut arguments = query.arguments();
        // With `--follow`, Git also skips commits that did not touch the file, so skip them here.
        let (git_skip, own_skip) = if query.path.is_some() { (0, skip) } else { (skip, 0) };
        arguments.push(format!("--skip={git_skip}"));
        arguments.push(format!("--max-count={}", limit + own_skip));
        arguments.push("--format=%x1e%H%x1f%P%x1f%an%x1f%at%x1f%s".into());
        if query.path.is_some() && query.lines.is_none() {
            arguments.push("--name-status".into());
        }
        arguments.extend(query.revisions());
        arguments.extend(query.paths());
        let mut entries = parse(&String::from_utf8_lossy(&self.run(arguments)?));
        entries.drain(..own_skip.min(entries.len()));
        if query.lines.is_some() && !entries.is_empty() {
            self.name_files(query, &mut entries)?;
        }
        Ok(entries)
    }

    /// `-L` does not say what name the file had in each commit.
    fn name_files(&self, query: &LogQuery, entries: &mut [LogEntry]) -> Result<(), GitError> {
        let query = LogQuery { lines: None, ..query.clone() };
        let of_file = self.log_page(&query, 0, usize::MAX >> 33)?;
        let mut files: HashMap<_, _> =
            of_file.into_iter().map(|entry| (entry.commit.hash, entry.file)).collect();
        for entry in entries {
            entry.file = files.remove(&entry.commit.hash).flatten();
        }
        Ok(())
    }

    /// The commits whose message, author or hash has `text`, in the order of the list.
    pub fn search_log(&self, query: &LogQuery, text: &str) -> Result<Vec<LogMatch>, GitError> {
        let wanted = fold(text.trim());
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let mut arguments = query.arguments();
        arguments.push("--format=%H%x1f%an <%ae>%x1f%B".into());
        arguments.extend(query.revisions());
        arguments.extend(query.paths());
        let output = self.run(arguments)?;
        let output = String::from_utf8_lossy(&output);
        let records = output.split('\0').filter(|record| !record.is_empty()).enumerate();
        let found = records.filter(|(_, record)| fold(record).contains(&wanted));
        let found = found.filter_map(|(index, record)| {
            let hash = record.split('\u{1f}').next()?.to_owned();
            Some(LogMatch { index, hash })
        });
        Ok(found.collect())
    }
}

/// Where lines of the text being edited, counted from 0, are in the last commit, counted from 1.
/// `None` when no commit has any of them.
pub fn committed_lines(committed: &str, edited: &str, lines: Range<u32>) -> Option<Range<u32>> {
    let (old, new) = (committed.lines().collect::<Vec<_>>(), edited.lines().collect::<Vec<_>>());
    let wanted = lines.start as usize..lines.end as usize;
    let mut found: Option<Range<usize>> = None;
    for block in similar::capture_diff_slices(similar::Algorithm::Myers, &old, &new) {
        let (before, after) = (block.old_range(), block.new_range());
        let (start, end) = (after.start.max(wanted.start), after.end.min(wanted.end));
        if start >= end || before.is_empty() {
            continue;
        }
        let part = match block.tag() {
            similar::DiffTag::Equal => {
                before.start + (start - after.start)..before.start + (end - after.start)
            }
            // The lines these ones replaced.
            _ => before,
        };
        found = Some(match found {
            Some(found) => found.start.min(part.start)..found.end.max(part.end),
            None => part,
        });
    }
    found.map(|found| found.start as u32 + 1..found.end as u32 + 1)
}

/// Without case or accents, so that "correcao" finds "Correção".
fn fold(text: &str) -> String {
    let plain = |letter: char| match letter {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    };
    text.chars().flat_map(char::to_lowercase).map(plain).collect()
}

fn parse(text: &str) -> Vec<LogEntry> {
    let entries = text.split('\u{1e}').filter_map(|record| {
        let (record, files) = record.split_once('\0').unwrap_or((record, ""));
        let mut fields = record.splitn(5, '\u{1f}');
        let hash = fields.next().filter(|hash| !hash.is_empty())?.to_owned();
        let parents = fields.next()?.split_whitespace().map(str::to_owned).collect();
        let author = fields.next()?.to_owned();
        let time = Timestamp::from_second(fields.next()?.parse().ok()?).ok()?;
        let subject = fields.next()?.to_owned();
        let file = parse_name_status(files.trim_start_matches(['\n', '\0']).as_bytes()).pop();
        Some(LogEntry { commit: Commit { hash, subject, author, time }, parents, file })
    });
    entries.collect()
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sandbox;
    use super::*;

    fn subjects(entries: &[LogEntry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.commit.subject.as_str()).collect()
    }

    fn query(scope: LogScope) -> LogQuery {
        LogQuery { scope, ..LogQuery::default() }
    }

    /// `main` and `feature/x`, merged, and a branch nobody merged.
    fn sandbox() -> Sandbox {
        let sandbox = Sandbox::new();
        sandbox.commit("a.cs", "um\n", "Início");
        sandbox.git(&["switch", "-q", "-c", "feature/x"]);
        sandbox.commit("b.cs", "um\n", "Correção do frete");
        sandbox.git(&["switch", "-q", "main"]);
        sandbox.commit("a.cs", "dois\n", "Principal");
        sandbox.git(&["merge", "-q", "--no-ff", "-m", "Junta", "feature/x"]);
        sandbox.git(&["switch", "-q", "-c", "solta"]);
        sandbox.commit("c.cs", "um\n", "Solta");
        sandbox.git(&["switch", "-q", "main"]);
        sandbox
    }

    #[test]
    fn pages_show_each_scope_with_the_parents() {
        let sandbox = sandbox();
        let all = sandbox.repository.log_page(&query(LogScope::All), 0, 10).unwrap();
        assert_eq!(all.len(), 5);
        let head = sandbox.repository.log_page(&query(LogScope::Head), 0, 10).unwrap();
        assert_eq!(head.len(), 4);
        assert_eq!((subjects(&head)[0], head[0].parents.len()), ("Junta", 2));
        assert_eq!(subjects(&head)[3], "Início");
        assert!(head[3].parents.is_empty());
        // The second page goes on from the first.
        let first = sandbox.repository.log_page(&query(LogScope::Head), 0, 2).unwrap();
        let rest = sandbox.repository.log_page(&query(LogScope::Head), 2, 10).unwrap();
        assert_eq!([first, rest].concat(), head);

        let branch = query(LogScope::Reference("refs/heads/feature/x".into()));
        let branch = sandbox.repository.log_page(&branch, 0, 10).unwrap();
        assert_eq!(subjects(&branch), ["Correção do frete", "Início"]);
        let own = LogQuery { first_parent: true, ..LogQuery::default() };
        let own = sandbox.repository.log_page(&own, 0, 10).unwrap();
        assert_eq!(subjects(&own), ["Junta", "Principal", "Início"]);
        let between = query(LogScope::Between("main".into(), "solta".into()));
        let between = sandbox.repository.log_page(&between, 0, 10).unwrap();
        assert_eq!(subjects(&between), ["Solta"]);
    }

    #[test]
    fn stashes_are_not_history() {
        let sandbox = sandbox();
        sandbox.write("a.cs", "guardado\n");
        sandbox.git(&["stash", "-q"]);
        let all = sandbox.repository.log_page(&query(LogScope::All), 0, 20).unwrap();
        assert_eq!(all.len(), 5);
    }

    #[test]
    fn the_history_of_a_file_goes_past_its_old_names() {
        let sandbox = Sandbox::new();
        let text = "um\ndois\ntrês\nquatro\ncinco\n";
        sandbox.commit("Pasta/Antigo.cs", text, "Cria");
        sandbox.commit("Outro.cs", "x\n", "Outro");
        sandbox.commit("Pasta/Antigo.cs", &text.replace("dois", "DOIS"), "Muda o dois");
        sandbox.git(&["mv", "Pasta/Antigo.cs", "Pasta/Novo.cs"]);
        sandbox.git(&["commit", "-qm", "Renomeia"]);
        sandbox.commit(
            "Pasta/Novo.cs",
            &text.replace("dois", "2").replace("cinco", "5"),
            "Números",
        );

        let file = LogQuery { path: Some("Pasta/Novo.cs".into()), ..LogQuery::default() };
        let found = sandbox.repository.log_page(&file, 0, 10).unwrap();
        assert_eq!(subjects(&found), ["Números", "Renomeia", "Muda o dois", "Cria"]);
        assert_eq!(found[2].file.as_ref().unwrap().path, Path::new("Pasta/Antigo.cs"));
        assert_eq!(found[1].file.as_ref().unwrap().original, Some("Pasta/Antigo.cs".into()));
        let page = sandbox.repository.log_page(&file, 2, 1).unwrap();
        assert_eq!(subjects(&page), ["Muda o dois"]);
        assert_eq!(sandbox.repository.search_log(&file, "muda").unwrap()[0].index, 2);

        let lines = LogQuery { lines: Some(5..6), ..file.clone() };
        let found = sandbox.repository.log_page(&lines, 0, 10).unwrap();
        assert_eq!(subjects(&found), ["Números", "Cria"]);
        assert_eq!(found[1].file.as_ref().unwrap().path, Path::new("Pasta/Antigo.cs"));
        let lines = LogQuery { lines: Some(1..2), ..file };
        assert_eq!(sandbox.repository.log_page(&lines, 0, 10).unwrap().len(), 1);
        assert_eq!(sandbox.repository.search_log(&lines, "cria").unwrap().len(), 1);

        let folder = LogQuery { path: Some("Pasta".into()), ..LogQuery::default() };
        let found = sandbox.repository.log_page(&folder, 0, 10).unwrap();
        assert_eq!(subjects(&found), ["Números", "Renomeia", "Muda o dois", "Cria"]);
    }

    #[test]
    fn lines_being_edited_are_found_in_the_last_commit() {
        let (old, new) = ("a\nb\nc\nd\n", "novo\na\nB\nc\nd\nfim\n");
        assert_eq!(committed_lines(old, new, 1..2), Some(1..2));
        assert_eq!(committed_lines(old, new, 2..5), Some(2..5));
        assert_eq!(committed_lines(old, new, 0..1), None);
        assert_eq!(committed_lines(old, new, 5..6), None);
        assert_eq!(committed_lines(old, new, 0..6), Some(1..5));
    }

    #[test]
    fn searches_the_message_the_author_and_the_hash() {
        let sandbox = sandbox();
        let head = query(LogScope::Head);
        let page = sandbox.repository.log_page(&head, 0, 10).unwrap();
        let search = |text: &str| sandbox.repository.search_log(&head, text).unwrap();
        let found = search("CORRECAO");
        assert_eq!(found.len(), 1);
        assert_eq!(page[found[0].index].commit.subject, "Correção do frete");
        assert_eq!(page[found[0].index].commit.hash, found[0].hash);
        assert_eq!(search("ana@example").len(), 4);
        assert_eq!(search(&page[1].commit.hash[3..12]).len(), 1);
        assert!(search("nada disso").is_empty() && search("  ").is_empty());
    }
}
