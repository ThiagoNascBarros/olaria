//! Reading, creating and reviewing pull requests.

use std::path::PathBuf;

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{GitHub, GitHubError, Slug, patch};
use crate::vcs::git::ChangeKind;

/// A pull request as it shows in a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub assignees: Vec<String>,
    pub draft: bool,
    /// The branch with the changes.
    pub head: String,
    /// The commit where that branch is.
    pub head_commit: String,
    /// The branch is in another repository, or in one that was deleted.
    pub is_from_fork: bool,
    pub base: String,
    pub is_open: bool,
    pub merged: bool,
    pub updated: Timestamp,
    pub address: String,
    /// In Markdown.
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullDetails {
    pub pull: Pull,
    pub files: Vec<FileChange>,
    /// What was said about the whole, the oldest first.
    pub events: Vec<Event>,
    /// What was said about some line.
    pub threads: Vec<Thread>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: PathBuf,
    pub original: Option<PathBuf>,
    pub kind: ChangeKind,
    pub additions: usize,
    pub deletions: usize,
    /// `None` when GitHub does not show it: a binary file or one that is too large.
    pub patch: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Commented,
    Approved,
    ChangesRequested,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub kind: EventKind,
    pub author: String,
    pub time: Timestamp,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// What the base has.
    Left,
    /// What the pull request leaves.
    Right,
}

/// A line of the differences of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinePlace {
    pub path: PathBuf,
    pub side: Side,
    /// Starting at 1.
    pub line: usize,
}

/// A conversation about a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    /// Of the first comment, the one that takes answers.
    pub id: u64,
    pub path: PathBuf,
    /// `None` when the line is no longer in the differences.
    pub place: Option<LinePlace>,
    pub comments: Vec<ThreadComment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadComment {
    pub author: String,
    pub time: Timestamp,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPull {
    pub title: String,
    pub body: String,
    pub head: String,
    pub base: String,
    pub draft: bool,
}

#[derive(Deserialize)]
struct RawUser {
    login: String,
}

/// The author of something whose account may have been deleted.
fn login(user: Option<RawUser>) -> String {
    user.map_or_else(|| "ghost".to_owned(), |it| it.login)
}

#[derive(Deserialize)]
struct RawRepository {
    full_name: String,
}

#[derive(Deserialize)]
struct RawBranch {
    #[serde(rename = "ref")]
    name: String,
    sha: String,
    repo: Option<RawRepository>,
}

#[derive(Deserialize)]
struct RawPull {
    number: u64,
    title: String,
    user: Option<RawUser>,
    #[serde(default)]
    assignees: Vec<RawUser>,
    #[serde(default)]
    draft: bool,
    head: RawBranch,
    base: RawBranch,
    state: String,
    merged_at: Option<Timestamp>,
    updated_at: Timestamp,
    html_url: String,
    body: Option<String>,
}

impl From<RawPull> for Pull {
    fn from(raw: RawPull) -> Self {
        let place = |branch: &RawBranch| branch.repo.as_ref().map(|it| it.full_name.clone());
        let head = place(&raw.head);
        Self {
            number: raw.number,
            title: raw.title,
            author: login(raw.user),
            assignees: raw.assignees.into_iter().map(|it| it.login).collect(),
            draft: raw.draft,
            is_from_fork: head.is_none() || head != place(&raw.base),
            head: raw.head.name,
            head_commit: raw.head.sha,
            base: raw.base.name,
            is_open: raw.state == "open",
            merged: raw.merged_at.is_some(),
            updated: raw.updated_at,
            address: raw.html_url,
            body: raw.body.unwrap_or_default(),
        }
    }
}

#[derive(Deserialize)]
struct RawFile {
    filename: String,
    previous_filename: Option<String>,
    status: String,
    #[serde(default)]
    additions: usize,
    #[serde(default)]
    deletions: usize,
    patch: Option<String>,
}

impl From<RawFile> for FileChange {
    fn from(raw: RawFile) -> Self {
        let kind = match raw.status.as_str() {
            "added" | "copied" => ChangeKind::Added,
            "removed" => ChangeKind::Deleted,
            "renamed" => ChangeKind::Renamed,
            _ => ChangeKind::Modified,
        };
        let original = raw.previous_filename.filter(|_| kind == ChangeKind::Renamed);
        // A file that only got another name has no hunks, and nothing is missing.
        let hunks = raw.patch.or_else(|| {
            (original.is_some() && raw.additions + raw.deletions == 0).then(String::new)
        });
        let patch =
            hunks.map(|hunks| patch::whole(kind, &raw.filename, original.as_deref(), &hunks));
        Self {
            path: raw.filename.into(),
            original: original.map(Into::into),
            kind,
            additions: raw.additions,
            deletions: raw.deletions,
            patch,
        }
    }
}

/// A comment, or a review, which has a state.
#[derive(Deserialize)]
struct RawEvent {
    user: Option<RawUser>,
    body: Option<String>,
    state: Option<String>,
    created_at: Option<Timestamp>,
    submitted_at: Option<Timestamp>,
}

impl RawEvent {
    fn read(self) -> Option<Event> {
        let kind = match self.state.as_deref() {
            Some("APPROVED") => EventKind::Approved,
            Some("CHANGES_REQUESTED") => EventKind::ChangesRequested,
            _ => EventKind::Commented,
        };
        let body = self.body.unwrap_or_default().trim().to_owned();
        // A review with only comments on lines says nothing by itself.
        if kind == EventKind::Commented && body.is_empty() {
            return None;
        }
        // Without a time, it was not sent yet.
        let time = self.submitted_at.or(self.created_at)?;
        Some(Event { kind, author: login(self.user), time, body })
    }
}

#[derive(Deserialize)]
struct RawComment {
    id: u64,
    in_reply_to_id: Option<u64>,
    path: String,
    line: Option<usize>,
    side: Option<String>,
    user: Option<RawUser>,
    created_at: Timestamp,
    body: String,
}

/// Puts each answer with what it answers.
fn threads(comments: Vec<RawComment>) -> Vec<Thread> {
    let mut threads: Vec<Thread> = Vec::new();
    for raw in comments {
        let comment =
            ThreadComment { author: login(raw.user), time: raw.created_at, body: raw.body };
        let parent = raw.in_reply_to_id;
        if let Some(thread) = threads.iter_mut().find(|it| Some(it.id) == parent) {
            thread.comments.push(comment);
            continue;
        }
        let path = PathBuf::from(raw.path);
        let side = if raw.side.as_deref() == Some("LEFT") { Side::Left } else { Side::Right };
        let place = raw.line.map(|line| LinePlace { path: path.clone(), side, line });
        // The first comment may have been deleted: its id still takes the answers.
        let id = parent.unwrap_or(raw.id);
        threads.push(Thread { id, path, place, comments: vec![comment] });
    }
    threads
}

fn path(slug: &Slug, rest: &str) -> String {
    format!("/repos/{slug}/{rest}")
}

/// A name inside an address, as in `feature/frete#1`.
fn encoded(text: &str) -> String {
    let mut result = String::new();
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                result.push(char::from(byte));
            }
            byte => result.push_str(&format!("%{byte:02X}")),
        }
    }
    result
}

impl GitHub {
    /// The open ones, the last changed first.
    pub fn pulls(&self, slug: &Slug) -> Result<Vec<Pull>, GitHubError> {
        let found: Vec<RawPull> =
            self.list(&path(slug, "pulls?state=open&sort=updated&direction=desc"))?;
        Ok(found.into_iter().map(Into::into).collect())
    }

    /// The open one of a branch of the repository itself.
    pub fn pull_of(&self, slug: &Slug, branch: &str) -> Result<Option<Pull>, GitHubError> {
        let head = format!("{}:{}", encoded(&slug.owner), encoded(branch));
        let found: Vec<RawPull> =
            self.get(&path(slug, &format!("pulls?state=open&head={head}")))?;
        Ok(found.into_iter().next().map(Into::into))
    }

    pub fn pull(&self, slug: &Slug, number: u64) -> Result<PullDetails, GitHubError> {
        let pull: RawPull = self.get(&path(slug, &format!("pulls/{number}")))?;
        let files: Vec<RawFile> = self.list(&path(slug, &format!("pulls/{number}/files")))?;
        let comments: Vec<RawEvent> =
            self.list(&path(slug, &format!("issues/{number}/comments")))?;
        let reviews: Vec<RawEvent> = self.list(&path(slug, &format!("pulls/{number}/reviews")))?;
        let lines: Vec<RawComment> = self.list(&path(slug, &format!("pulls/{number}/comments")))?;
        let mut events: Vec<_> =
            comments.into_iter().chain(reviews).filter_map(RawEvent::read).collect();
        events.sort_by_key(|event| event.time);
        Ok(PullDetails {
            pull: pull.into(),
            files: files.into_iter().map(Into::into).collect(),
            events,
            threads: threads(lines),
        })
    }

    /// The branch new pull requests usually go to.
    pub fn default_branch(&self, slug: &Slug) -> Result<String, GitHubError> {
        #[derive(Deserialize)]
        struct Found {
            default_branch: String,
        }
        Ok(self.get::<Found>(&format!("/repos/{slug}"))?.default_branch)
    }

    pub fn create_pull(&self, slug: &Slug, new: &NewPull) -> Result<Pull, GitHubError> {
        let NewPull { title, body, head, base, draft } = new;
        let body = json!({
            "title": title, "body": body, "head": head, "base": base, "draft": draft,
        });
        Ok(self.post::<RawPull>(&path(slug, "pulls"), &body)?.into())
    }

    /// Says something about the whole.
    pub fn comment(&self, slug: &Slug, number: u64, text: &str) -> Result<(), GitHubError> {
        let path = path(slug, &format!("issues/{number}/comments"));
        self.post::<Value>(&path, &json!({ "body": text })).map(drop)
    }

    /// Says something about a line of the last commit.
    pub fn comment_line(
        &self,
        slug: &Slug,
        pull: &Pull,
        place: &LinePlace,
        text: &str,
    ) -> Result<(), GitHubError> {
        let side = match place.side {
            Side::Left => "LEFT",
            Side::Right => "RIGHT",
        };
        let body = json!({
            "body": text, "commit_id": pull.head_commit, "path": place.path, "side": side,
            "line": place.line,
        });
        self.post::<Value>(&path(slug, &format!("pulls/{}/comments", pull.number)), &body).map(drop)
    }

    pub fn answer(
        &self,
        slug: &Slug,
        number: u64,
        thread: u64,
        text: &str,
    ) -> Result<(), GitHubError> {
        let path = path(slug, &format!("pulls/{number}/comments/{thread}/replies"));
        self.post::<Value>(&path, &json!({ "body": text })).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::{super::testing::Server, *};

    const PULL: &str = r#"{"number":12,"title":"Calcula o frete","user":{"login":"ana"},
        "assignees":[{"login":"bia"}],"draft":false,"state":"open","merged_at":null,
        "updated_at":"2026-12-23T10:00:00Z","html_url":"https://github.com/ana/loja/pull/12",
        "body":null,
        "head":{"ref":"feature/frete","sha":"abc","repo":{"full_name":"ana/loja"}},
        "base":{"ref":"main","sha":"def","repo":{"full_name":"ana/loja"}}}"#;

    fn slug() -> Slug {
        Slug { owner: "ana".into(), name: "loja".into() }
    }

    #[test]
    fn reads_every_page_of_the_list() {
        let page = format!("[{}]", [PULL; 100].join(","));
        let fork = PULL.replace(
            r#""sha":"abc","repo":{"full_name":"ana/loja"}"#,
            r#""sha":"abc","repo":null"#,
        );
        let server = Server::start([
            (
                "GET /repos/ana/loja/pulls?state=open&sort=updated&direction=desc&per_page=100&page=1 ",
                200,
                &page,
            ),
            (
                "GET /repos/ana/loja/pulls?state=open&sort=updated&direction=desc&per_page=100&page=2 ",
                200,
                &format!("[{fork}]"),
            ),
            ("GET /repos/ana/loja/pulls?state=open&head=ana:feature%2Ffrete%231 ", 200, "[]"),
        ]);
        let github = GitHub::new(server.address(), "x");
        let pulls = github.pulls(&slug()).unwrap();
        assert_eq!(pulls.len(), 101);
        assert_eq!((pulls[0].author.as_str(), pulls[0].head.as_str()), ("ana", "feature/frete"));
        assert_eq!(pulls[0].assignees, ["bia"]);
        assert!(!pulls[0].is_from_fork && pulls[100].is_from_fork);
        assert_eq!(github.pull_of(&slug(), "feature/frete#1").unwrap(), None);
        server.finish();
    }

    #[test]
    fn reads_a_pull_request_with_its_conversations() {
        let server = Server::start([
            ("GET /repos/ana/loja/pulls/12 ", 200, PULL),
            (
                "GET /repos/ana/loja/pulls/12/files?",
                200,
                r#"[{"filename":"Frete.cs","status":"modified","additions":1,"deletions":1,
                     "patch":"@@ -1 +1 @@\n-a\n+b"},
                    {"filename":"novo.cs","previous_filename":"velho.cs","status":"renamed"},
                    {"filename":"foto.png","status":"added"}]"#,
            ),
            (
                "GET /repos/ana/loja/issues/12/comments?",
                200,
                r#"[{"user":{"login":"bia"},"body":"Quando sai?","created_at":"2026-12-23T12:00:00Z"}]"#,
            ),
            (
                "GET /repos/ana/loja/pulls/12/reviews?",
                200,
                r#"[{"user":{"login":"bia"},"body":"","state":"COMMENTED","submitted_at":"2026-12-23T11:00:00Z"},
                    {"user":null,"body":"","state":"APPROVED","submitted_at":"2026-12-23T11:30:00Z"}]"#,
            ),
            (
                "GET /repos/ana/loja/pulls/12/comments?",
                200,
                r#"[{"id":1,"path":"Frete.cs","line":1,"side":"RIGHT","user":{"login":"bia"},
                     "created_at":"2026-12-23T11:00:00Z","body":"Por que 20?"},
                    {"id":2,"path":"Frete.cs","line":null,"side":"LEFT","user":{"login":"bia"},
                     "created_at":"2026-12-23T11:01:00Z","body":"Antigo"},
                    {"id":3,"in_reply_to_id":1,"path":"Frete.cs","line":1,"side":"RIGHT",
                     "user":{"login":"ana"},"created_at":"2026-12-23T11:02:00Z","body":"Tabela"}]"#,
            ),
        ]);
        let details = GitHub::new(server.address(), "x").pull(&slug(), 12).unwrap();
        server.finish();
        let kinds: Vec<_> = details.files.iter().map(|it| it.kind).collect();
        assert_eq!(kinds, [ChangeKind::Modified, ChangeKind::Renamed, ChangeKind::Added]);
        assert!(details.files[0].patch.as_ref().unwrap().contains("+++ b/Frete.cs"));
        assert!(details.files[1].patch.is_some() && details.files[2].patch.is_none());
        let events: Vec<_> =
            details.events.iter().map(|it| (it.author.as_str(), it.kind)).collect();
        assert_eq!(events, [("ghost", EventKind::Approved), ("bia", EventKind::Commented)]);
        let sizes: Vec<_> = details.threads.iter().map(|it| it.comments.len()).collect();
        assert_eq!(sizes, [2, 1]);
        let place = LinePlace { path: "Frete.cs".into(), side: Side::Right, line: 1 };
        assert_eq!(details.threads[0].place, Some(place));
        assert_eq!(details.threads[1].place, None);
    }

    #[test]
    fn writes_what_was_said_where_it_belongs() {
        let server = Server::start([
            ("POST /repos/ana/loja/pulls ", 201, PULL),
            ("POST /repos/ana/loja/issues/12/comments ", 201, "{}"),
            ("POST /repos/ana/loja/pulls/12/comments ", 201, "{}"),
            ("POST /repos/ana/loja/pulls/12/comments/1/replies ", 201, "{}"),
        ]);
        let github = GitHub::new(server.address(), "x");
        let new = NewPull {
            title: "Calcula o frete".into(),
            body: "Com \"aspas\"".into(),
            head: "feature/frete".into(),
            base: "main".into(),
            draft: true,
        };
        let pull = github.create_pull(&slug(), &new).unwrap();
        github.comment(&slug(), 12, "Quando sai?").unwrap();
        let place = LinePlace { path: "Frete.cs".into(), side: Side::Left, line: 7 };
        github.comment_line(&slug(), &pull, &place, "Por quê?").unwrap();
        github.answer(&slug(), 12, 1, "Tabela").unwrap();
        let requests = server.finish();
        assert!(requests[0].contains(r#""draft":true"#) && requests[0].contains(r#"\"aspas\""#));
        for part in [r#""commit_id":"abc""#, r#""side":"LEFT""#, r#""line":7"#, "Frete.cs"] {
            assert!(requests[2].contains(part), "{part}: {}", requests[2]);
        }
    }

    #[test]
    fn failures_say_what_to_do() {
        let invalid = r#"{"message":"Validation Failed","errors":[
            {"resource":"PullRequest","message":"A pull request already exists for ana:x."}]}"#;
        let server = Server::start([
            ("GET ", 404, "{}"),
            ("GET ", 422, invalid),
            ("GET ", 403, r#"{"message":"Resource not accessible by personal access token"}"#),
            ("GET ", 200, "não é json"),
        ]);
        let github = GitHub::new(server.address(), "x");
        let mut errors = (0..4).map(|_| github.pulls(&slug()).unwrap_err().to_string());
        assert!(errors.next().unwrap().contains("não encontrou"));
        assert!(errors.next().unwrap().contains("already exists"));
        assert!(errors.next().unwrap().contains("not accessible"));
        assert!(errors.next().unwrap().contains("não entende"));
        server.finish();
        let error = GitHub::new("http://127.0.0.1:1", "x").pulls(&slug()).unwrap_err();
        assert!(matches!(error, GitHubError::Connection(_)), "{error}");
    }
}
