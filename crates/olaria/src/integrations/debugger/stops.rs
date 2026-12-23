//! What happens between the program stopping and the user knowing: the rules of the breakpoints
//! may tell it to go on.

use gpui_kit::{AsyncApp, SharedString, WeakEntity};
use olaria_core::debug::{
    breakpoint::Breakpoint,
    eval::Variable,
    hit_rules::{Decision, Place, matches},
    tracepoint::Message,
};
use serde_json::{Value, json};

use super::{Debugger, Frame, Session, SessionId, client::request};

/// Why the program stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Cause {
    Breakpoint,
    Step,
    /// A pause or, with its text, an exception.
    Other(Option<SharedString>),
}

/// The step in progress. Going on from a breakpoint that does not stop would lose it: the program
/// has to come back to where the step ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Step {
    thread: i64,
    /// Calls in the stack where it ends.
    depth: usize,
    /// Whether it ends at the start of a line.
    whole_line: bool,
    /// Goes into the calls: any place inside is where it ends.
    enters: bool,
    /// The program is on its way back, after a breakpoint in the middle.
    is_returning: bool,
}

impl Step {
    pub(super) fn new(command: &str, thread: i64, depth: usize) -> Option<Self> {
        let step = Self { thread, depth, whole_line: true, enters: false, is_returning: false };
        match command {
            "next" => Some(step),
            "stepOut" => Some(Self { depth: depth.saturating_sub(1), whole_line: false, ..step }),
            "stepIn" => Some(Self { enters: true, ..step }),
            _ => None,
        }
    }

    /// What to ask next, from a place `depth` calls deep. `None`: the step is over.
    fn go_on(&mut self, depth: usize) -> Option<&'static str> {
        if depth > self.depth && !self.enters {
            self.is_returning = true;
            return Some("stepOut");
        }
        // Back in the middle of the line.
        (std::mem::take(&mut self.is_returning) && self.whole_line).then_some("next")
    }
}

impl Session {
    /// Keeps where the debugger put a breakpoint, or that it has no code.
    pub(super) fn bind(&mut self, answer: &Value) {
        let number = answer["id"].as_i64().unwrap_or_default();
        let Some(id) = self.numbers.get(&number) else { return };
        match answer["verified"].as_bool() {
            Some(true) => {
                self.lines.insert(*id, answer["line"].as_i64().unwrap_or_default());
            }
            _ => {
                self.lines.remove(id);
            }
        }
    }
}

impl Debugger {
    /// The breakpoints at the place where the program stopped.
    fn points_at(&self, id: SessionId, frames: &[Frame]) -> Vec<Breakpoint> {
        let (Some(session), Some(frame)) =
            (self.sessions.iter().find(|session| session.id == id), frames.first())
        else {
            return Vec::new();
        };
        let line_of = |point: &Breakpoint| {
            let bound = session.lines.get(&point.id).and_then(|line| usize::try_from(*line).ok());
            bound.unwrap_or(point.line + 1)
        };
        let active = self.breakpoints.iter().filter(|point| point.enabled);
        let here = active.clone().filter(|point| {
            let source = frame.source.as_ref().filter(|_| point.function.is_none());
            source.is_some_and(|(path, line)| {
                *path == point.path && line_of(point) == *line as usize + 1
            })
        });
        let here: Vec<_> = here.cloned().collect();
        if !here.is_empty() {
            return here;
        }
        let functions = active
            .filter(|point| point.function.as_deref().is_some_and(|it| is_named(&frame.name, it)));
        functions.cloned().collect()
    }

    fn place(&self, id: SessionId, thread: i64, name: &str, frames: &[Frame]) -> Place {
        let session = self.sessions.iter().find(|session| session.id == id);
        Place {
            thread,
            thread_name: name.to_owned(),
            process: session.and_then(|session| session.process).unwrap_or_default(),
            process_name: session.map(|session| session.name.to_string()).unwrap_or_default(),
            calls: frames.iter().map(|frame| frame.name.clone()).collect(),
        }
    }

    /// Applies the rules of the breakpoints. Returns `true` if the program went on, and there is
    /// nothing to show.
    pub(super) async fn passes_by(
        this: &WeakEntity<Self>,
        id: SessionId,
        thread: i64,
        cause: &Cause,
        frames: &[Frame],
        cx: &mut AsyncApp,
    ) -> bool {
        let stops = match cause {
            Cause::Breakpoint => {
                let points = this.read_with(cx, |this, _| this.points_at(id, frames));
                let points = points.unwrap_or_default();
                let has_arrived =
                    this.read_with(cx, |this, _| this.has_arrived(id, frames)).unwrap_or(true);
                let has_points = !points.is_empty();
                (!has_points || Self::apply_rules(this, id, thread, points, frames, cx).await)
                    || has_arrived
            }
            // The step ends here whatever the rules say, but the hit counts and the message is
            // written. On the way back the line has already run.
            Cause::Step => {
                let points = this.read_with(cx, |this, _| {
                    let session = this.sessions.iter().find(|session| session.id == id);
                    let step = session.and_then(|session| session.step);
                    let is_new = step.is_some_and(|step| !step.is_returning && step.whole_line);
                    if is_new { this.points_at(id, frames) } else { Vec::new() }
                });
                let points = points.unwrap_or_default();
                if !points.is_empty() {
                    Self::apply_rules(this, id, thread, points, frames, cx).await;
                }
                false
            }
            Cause::Other(_) => true,
        };
        let is_step = *cause == Cause::Step;
        let goes_on = this.update(cx, |this, cx| {
            let Some(session) = this.sessions.iter_mut().find(|session| session.id == id) else {
                return true;
            };
            if stops {
                session.step = None;
                return false;
            }
            let next = match &mut session.step {
                // A step ends here, unless it was coming back from a breakpoint.
                Some(step) if is_step && !step.is_returning => None,
                // Another thread got in the way: the step starts over in its own.
                Some(step) if step.thread != thread => Some(("next", step.thread)),
                Some(step) => step.go_on(frames.len()).map(|command| (command, thread)),
                None if is_step => None,
                None => Some(("continue", thread)),
            };
            let Some((command, thread)) = next else {
                session.step = None;
                return false;
            };
            let sending = request(&session.client, command, json!({"threadId": thread}));
            Self::report(sending, cx);
            true
        });
        if let Ok(false) = goes_on {
            this.update(cx, |this, cx| this.end_trip(id, cx)).ok();
        }
        goes_on.unwrap_or(true)
    }

    /// Counts the hits and writes the messages. Returns whether the program stays stopped.
    async fn apply_rules(
        this: &WeakEntity<Self>,
        id: SessionId,
        thread: i64,
        points: Vec<Breakpoint>,
        frames: &[Frame],
        cx: &mut AsyncApp,
    ) -> bool {
        if points.is_empty() {
            return true;
        }
        let asks_name = |point: &Breakpoint| {
            let texts = [&point.filter, &point.message];
            texts.into_iter().flatten().any(|text| {
                text.contains("$TNAME") || text.to_ascii_lowercase().contains("threadname")
            })
        };
        let name = match points.iter().any(asks_name) {
            true => Self::thread_name(this, id, thread, cx).await,
            false => String::new(),
        };
        let Ok(place) = this.read_with(cx, |this, _| this.place(id, thread, &name, frames)) else {
            return true;
        };
        let frame = frames.first().map(|frame| frame.id).unwrap_or_default();
        let mut stops = false;
        for point in points {
            let watched = point.condition.clone().filter(|_| point.when_changed);
            let value = Self::values_in(this, id, frame, watched.into_iter().collect(), cx).await;
            let decision = this.update(cx, |this, cx| {
                let session = this.sessions.iter_mut().find(|session| session.id == id)?;
                let decision = session.hits.hit(&point, &place, value.first().map(String::as_str));
                if let Some(Err(error)) =
                    point.filter.as_deref().map(|filter| matches(filter, &place))
                {
                    this.log(id, &format!("{}: {error}", point.name()), cx);
                }
                cx.notify();
                Some(decision)
            });
            let Ok(Some(decision)) = decision else { return true };
            if decision == Decision::Skip {
                continue;
            }
            if let Some(message) = point.message.as_deref().map(Message::parse) {
                let values = Self::values_in(this, id, frame, message.expressions(), cx).await;
                let text = message.fill(&values, &place);
                this.update(cx, |this, cx| this.log(id, &text, cx)).ok();
            }
            if decision == Decision::Stop {
                stops = true;
                if point.temporary {
                    this.update(cx, |this, cx| this.remove_breakpoint(point.id, cx)).ok();
                }
            }
        }
        stops
    }

    async fn thread_name(
        this: &WeakEntity<Self>,
        id: SessionId,
        thread: i64,
        cx: &mut AsyncApp,
    ) -> String {
        let asking = this.read_with(cx, |this, _| {
            let session = this.sessions.iter().find(|session| session.id == id)?;
            Some(request(&session.client, "threads", json!({})))
        });
        let Ok(Some(asking)) = asking else { return String::new() };
        let body = asking.await.unwrap_or_default();
        let mut threads = body["threads"].as_array().into_iter().flatten();
        let found = threads.find(|it| it["id"].as_i64() == Some(thread));
        found.and_then(|it| it["name"].as_str()).unwrap_or_default().to_owned()
    }

    /// Values as a message shows them: the text itself, without quotes, or why it failed.
    async fn values_in(
        this: &WeakEntity<Self>,
        id: SessionId,
        frame: i64,
        expressions: Vec<String>,
        cx: &mut AsyncApp,
    ) -> Vec<String> {
        let mut values = Vec::new();
        for expression in expressions {
            let arguments = json!({"expression": expression, "frameId": frame, "context": "watch"});
            let asking = this.read_with(cx, |this, _| {
                let session = this.sessions.iter().find(|session| session.id == id)?;
                Some(request(&session.client, "evaluate", arguments))
            });
            let Ok(Some(asking)) = asking else { return values };
            values.push(match asking.await {
                Ok(body) => {
                    let variable = Variable::from_evaluation(&expression, &body);
                    variable.text().unwrap_or(variable.value)
                }
                Err(error) => Variable::failed(&expression, &error.to_string()).value,
            });
        }
        values
    }
}

/// Whether the call `Loja.Pedido.Calcular(int)` is of the function `Pedido.Calcular`.
fn is_named(call: &str, function: &str) -> bool {
    let bare = |name: &str| name.split('(').next().unwrap_or_default().trim().to_owned();
    let (call, function) = (bare(call), bare(function));
    call == function || call.ends_with(&format!(".{function}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_survives_the_breakpoints_in_the_middle() {
        let mut over = Step::new("next", 1, 2).unwrap();
        // Three calls deep, then two, then back in the line.
        assert_eq!(over.go_on(4), Some("stepOut"));
        assert_eq!(over.go_on(3), Some("stepOut"));
        assert_eq!(over.go_on(2), Some("next"));
        assert_eq!(over.go_on(2), None);
        let mut out = Step::new("stepOut", 1, 3).unwrap();
        assert_eq!(out.go_on(5), Some("stepOut"));
        assert_eq!(out.go_on(2), None);
        assert_eq!(Step::new("stepIn", 1, 3).unwrap().go_on(4), None);
        assert_eq!(Step::new("continue", 1, 3), None);
    }

    #[test]
    fn a_function_is_known_by_the_end_of_its_name() {
        assert!(is_named("Loja.Pedido.Calcular(int)", "Pedido.Calcular"));
        assert!(is_named("Pedido.Calcular()", "Pedido.Calcular(int)"));
        assert!(!is_named("MeuPedido.Calcular()", "Pedido.Calcular"));
    }
}
