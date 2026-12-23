//! The history as the repository window shows it: pages of commits with their parents, and the
//! search through all of it.

use jiff::Timestamp;

use super::{Commit, GitError, Repository};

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub commit: Commit,
    pub parents: Vec<String>,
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
        arguments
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
        arguments.push(format!("--skip={skip}"));
        arguments.push(format!("--max-count={limit}"));
        arguments.push("--format=%H%x1f%P%x1f%an%x1f%at%x1f%s".into());
        arguments.extend(query.revisions());
        arguments.push("--".into());
        Ok(parse(&String::from_utf8_lossy(&self.run(arguments)?)))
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
        arguments.push("--".into());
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
    let entries = text.split('\0').filter_map(|record| {
        let mut fields = record.splitn(5, '\u{1f}');
        let hash = fields.next().filter(|hash| !hash.is_empty())?.to_owned();
        let parents = fields.next()?.split_whitespace().map(str::to_owned).collect();
        let author = fields.next()?.to_owned();
        let time = Timestamp::from_second(fields.next()?.parse().ok()?).ok()?;
        let subject = fields.next()?.to_owned();
        Some(LogEntry { commit: Commit { hash, subject, author, time }, parents })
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
        LogQuery { scope, first_parent: false }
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
        let own = LogQuery { scope: LogScope::Head, first_parent: true };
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
