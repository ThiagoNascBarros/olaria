//! The errors of the files that are not open (OLARIA-045), when the user wants the whole solution
//! analyzed, and what the server can do about an error.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::Result;
use gpui_kit::{Context, Task};
use olaria_core::language::{
    csharp::{path_to_uri, uri_to_path},
    edit_plan::{Operation, operations},
    options::AnalysisScope,
    problem::{Problem, Severity},
    problem_actions::Offers,
};
use serde_json::{Value, json};

use super::{
    CSharp, LanguageEvent, LanguageStatus,
    convert::{request, to_problem},
};

/// The part of the server that looks at closed files too.
const WHOLE: &str = "WorkspaceDocumentsAndProject";
/// After a failure, such as a request the server cancelled because the solution changed.
const RETRY: Duration = Duration::from_secs(5);

/// The server answers as soon as a file changes on disk, often before it has read the change, and
/// then waits for the next one. So Olaria asks again when things are quiet, each time later while
/// there is no news.
const QUIET: Duration = Duration::from_secs(2);
const QUIET_ENOUGH: Duration = Duration::from_secs(20);
/// Answers that come this soon after asking again are probably about it, not about another change.
const NUDGED: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Whole {
    /// Of the files that are not open, with the mark that tells the server what Olaria has.
    closed: HashMap<PathBuf, Closed>,
    /// Codes that only a build finds.
    build_only: HashSet<String>,
    task: Option<Task<()>>,
    nudge: Option<Task<()>>,
    nudged: Option<Instant>,
    /// How long the last nudge waited.
    waited: Duration,
}

#[derive(Default)]
struct Closed {
    uri: String,
    mark: Option<String>,
    problems: Vec<Problem>,
}

impl Whole {
    fn marks(&self) -> Vec<Value> {
        let marks = self.closed.values().filter_map(|file| Some((&file.uri, file.mark.as_ref()?)));
        marks.map(|(uri, mark)| json!({"uri": uri, "value": mark})).collect()
    }

    /// The files that changed since the last answer. Whether any error did.
    fn receive(&mut self, report: &Value) -> bool {
        let mut changed = false;
        for item in report["items"].as_array().into_iter().flatten() {
            // "unchanged" keeps what is here.
            if item["kind"] != "full" {
                continue;
            }
            let Some(uri) = item["uri"].as_str() else { continue };
            let Some(path) = uri_to_path(uri) else { continue };
            let problems = problems(&path, &item["items"]);
            let mark = item["resultId"].as_str().map(str::to_owned);
            let before = self.closed.remove(&path).unwrap_or_default();
            changed |= before.problems != problems;
            if mark.is_some() || !problems.is_empty() {
                self.closed.insert(path, Closed { uri: uri.to_owned(), mark, problems });
            }
        }
        changed
    }
}

fn problems(path: &Path, items: &Value) -> Vec<Problem> {
    let items: Vec<lsp_types::Diagnostic> =
        serde_json::from_value(items.clone()).unwrap_or_default();
    items.iter().filter(|item| is_listed(item)).map(|item| to_problem(path, item)).collect()
}

/// Hints, such as "can be simplified", become quick actions and stay out of the list.
pub(super) fn is_listed(item: &lsp_types::Diagnostic) -> bool {
    item.severity.is_some_and(|severity| severity <= lsp_types::DiagnosticSeverity::INFORMATION)
}

impl CSharp {
    /// The errors of every file the server told about, open or not.
    pub fn problems(&self) -> impl Iterator<Item = &Problem> {
        let open = self.documents.values().flat_map(|document| &document.problems);
        let closed = self.whole.closed.iter();
        let closed = closed.filter(|(path, _)| !self.documents.contains_key(*path));
        open.chain(closed.flat_map(|(_, file)| &file.problems))
    }

    /// Whether this file's errors come live from the server.
    pub fn covers(&self, path: &Path) -> bool {
        self.status == LanguageStatus::Ready
            && (self.documents.contains_key(path) || self.whole.closed.contains_key(path))
    }

    pub fn build_only(&self) -> &HashSet<String> {
        &self.whole.build_only
    }

    pub fn analyzes_solution(&self) -> bool {
        self.insight.analysis() == AnalysisScope::Solution
    }

    /// The solution finished loading.
    pub(super) fn learn_build_only(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let asking = request(&client, "workspace/buildOnlyDiagnosticIds", json!({}));
        cx.spawn(async move |this, cx| {
            let Ok(answer) = asking.await else { return };
            let ids = answer["ids"].as_array().into_iter().flatten();
            let ids = ids.filter_map(Value::as_str).map(str::to_owned).collect();
            this.update(cx, |this, cx| {
                this.whole.build_only = ids;
                cx.emit(LanguageEvent::Problems);
            })
            .ok();
        })
        .detach();
    }

    /// Follows the errors of the whole solution, or stops, by the option.
    pub(super) fn follow_solution(&mut self, cx: &mut Context<Self>) {
        if !self.analyzes_solution() {
            self.whole.task = None;
            self.whole.nudge = None;
            if !self.whole.closed.is_empty() {
                self.whole.closed.clear();
                cx.emit(LanguageEvent::Problems);
            }
            return;
        }
        if self.whole.task.is_some() || self.status != LanguageStatus::Ready {
            return;
        }
        self.whole.task = Some(cx.spawn(async move |this, cx| {
            loop {
                let asking = this.update(cx, |this, _| {
                    let params = json!({
                        "identifier": WHOLE,
                        "previousResultIds": this.whole.marks(),
                    });
                    Some(request(this.client.as_ref()?, "workspace/diagnostic", params))
                });
                let Ok(Some(asking)) = asking else { return };
                // Once it told everything, the server only answers again after something changes.
                let Ok(report) = asking.await else {
                    cx.background_executor().timer(RETRY).await;
                    continue;
                };
                let received = this.update(cx, |this, cx| {
                    if this.whole.receive(&report) {
                        cx.emit(LanguageEvent::Problems);
                    }
                    let told = report["items"].as_array().is_some_and(|items| !items.is_empty());
                    let by_itself = this.whole.nudged.is_none_or(|at| at.elapsed() > NUDGED);
                    let wait = match told || by_itself {
                        true => QUIET,
                        false => this.whole.waited * 2,
                    };
                    if wait < QUIET_ENOUGH {
                        this.nudge_after(wait, cx);
                    }
                });
                if received.is_err() {
                    return;
                }
            }
        }));
    }

    /// Makes the server look at the solution once more. It only does after a document changes, so
    /// an empty one, of no project, comes and goes.
    fn nudge_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.whole.waited = wait;
        self.whole.nudge = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, _| {
                const URI: &str = "untitled:olaria.txt";
                let document =
                    json!({"uri": URI, "languageId": "plaintext", "version": 1, "text": ""});
                this.whole.nudged = Some(Instant::now());
                this.notify("textDocument/didOpen", json!({"textDocument": document}));
                this.notify("textDocument/didClose", json!({"textDocument": {"uri": URI}}));
            })
            .ok();
        }));
    }

    /// What the server can do about a problem. `None` when it cannot answer now.
    pub fn offers(&self, problem: &Problem) -> Option<impl Future<Output = Offers> + use<>> {
        let client = self.ready_client()?;
        let position = |(line, character)| json!({"line": line, "character": character});
        let range = json!({"start": position(problem.position), "end": position(problem.end)});
        let severity = match problem.severity {
            Severity::Error => 1,
            Severity::Warning => 2,
            Severity::Info => 3,
        };
        let params = json!({
            "textDocument": {"uri": path_to_uri(&problem.path)},
            "range": range,
            "context": {"diagnostics": [{
                "range": range,
                "code": problem.code,
                "message": problem.message,
                "severity": severity,
            }]},
        });
        let asking = request(&client, "textDocument/codeAction", params);
        let code = problem.code.clone();
        // The server does not have those only a build finds, but the compiler obeys the file.
        let configurable = problem.severity != Severity::Error;
        Some(async move {
            let mut offers = Offers::read(&asking.await.unwrap_or_default(), &code);
            offers.severity |= configurable;
            offers
        })
    }

    /// What suppressing it changes. `action` is one of the [`Offers`].
    pub fn suppression(
        &self,
        action: Value,
    ) -> Option<impl Future<Output = Result<Vec<Operation>>> + use<>> {
        self.resolved("codeAction/resolve", action)
    }

    /// `params` come from [`Offers::fix_all`].
    pub fn fix_all(
        &self,
        params: Value,
    ) -> Option<impl Future<Output = Result<Vec<Operation>>> + use<>> {
        self.resolved("codeAction/resolveFixAll", params)
    }

    fn resolved(
        &self,
        method: &'static str,
        params: Value,
    ) -> Option<impl Future<Output = Result<Vec<Operation>>> + use<>> {
        let asking = request(&*self.ready_client()?, method, params);
        Some(async move { Ok(operations(&asking.await?["edit"])?) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, mark: Option<&str>, codes: &[&str]) -> Value {
        let items: Vec<_> = codes
            .iter()
            .map(|code| {
                let place = json!({"line": 1, "character": 2});
                json!({"range": {"start": place, "end": place}, "code": code, "message": "m",
                       "severity": if code.starts_with("IDE") { 4 } else { 2 }})
            })
            .collect();
        json!({"kind": "full", "uri": format!("file:///Loja/{name}"), "resultId": mark,
               "items": items})
    }

    fn codes(whole: &Whole) -> Vec<&str> {
        whole.closed.values().flat_map(|it| &it.problems).map(|it| it.code.as_str()).collect()
    }

    #[test]
    fn keeps_what_did_not_change_and_drops_what_is_gone() {
        let mut whole = Whole::default();
        let first = json!({"items": [file("A.cs", Some("1"), &["CS0219", "IDE0005"])]});
        assert!(whole.receive(&first));
        assert_eq!(codes(&whole), ["CS0219"]);
        assert_eq!(whole.marks(), [json!({"uri": "file:///Loja/A.cs", "value": "1"})]);

        assert!(!whole.receive(&json!({"items": []})));
        let same = json!({"kind": "unchanged", "uri": "file:///Loja/A.cs", "resultId": "1"});
        assert!(!whole.receive(&json!({"items": [same]})));
        assert_eq!(codes(&whole), ["CS0219"]);

        assert!(whole.receive(&json!({"items": [file("A.cs", None, &[])]})));
        assert!(whole.closed.is_empty() && whole.marks().is_empty());
    }
}
