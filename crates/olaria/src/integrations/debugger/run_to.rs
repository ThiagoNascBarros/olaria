//! "Executar até o Cursor", "Forçar Execução até o Cursor" and "Entrar em Específico"
//! (OLARIA-051): the program goes on until a line, where there is a breakpoint only for this trip.

use std::path::PathBuf;

use gpui_kit::Context;
use olaria_core::debug::{
    breakpoint::{Breakpoint, BreakpointId},
    step_targets::{self, Call},
};

use super::{Debugger, Frame, SessionId, breakpoints::Target};

/// The number of the breakpoint of the trip. The user's are counted from 1.
pub(super) const TRIP: BreakpointId = BreakpointId::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trip {
    /// The breakpoints on the way stop the program first.
    Run,
    /// They are out until it gets there.
    Force,
    /// Into a call of the current line. If the call does not happen, it ends at the next line.
    StepInto,
}

/// Where the program is going.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    pub path: PathBuf,
    /// 0-based.
    pub line: usize,
    pub trip: Trip,
}

impl Destination {
    /// The breakpoints to send for `target` during the trip.
    pub(super) fn adjust(&self, target: &Target, points: &mut Vec<Breakpoint>) {
        if self.trip == Trip::Force {
            points.clear();
        }
        if *target == Target::File(self.path.clone()) {
            // The debugger keeps one for each line, and this one has no conditions.
            points.retain(|point| point.line != self.line);
            points.push(Breakpoint { id: TRIP, ..Breakpoint::at(&self.path, self.line) });
        }
    }
}

impl Debugger {
    /// Goes on until the line. Without a program, the next one starts with this destination.
    pub fn run_to(&mut self, destination: Destination, cx: &mut Context<Self>) {
        let trip = destination.trip;
        let Some(session) = self.session_mut().filter(|session| session.is_stopped()) else {
            self.next_destination = Some(destination);
            return;
        };
        session.destination = Some(destination);
        let id = session.id;
        self.send_for_trip(id, trip, cx);
        match trip {
            Trip::Run | Trip::Force => self.resume("continue", cx),
            // The step is what ends it when the call does not happen.
            Trip::StepInto => self.resume("next", cx),
        }
    }

    /// Forgets the destination of the next program: it starts on its own.
    pub fn clear_destination(&mut self) {
        self.next_destination = None;
    }

    /// Whether the program is where it was going.
    pub(super) fn has_arrived(&self, id: SessionId, frames: &[Frame]) -> bool {
        let session = self.sessions.iter().find(|session| session.id == id);
        let Some((session, destination)) =
            session.and_then(|session| Some((session, session.destination.as_ref()?)))
        else {
            return false;
        };
        let bound = session.lines.get(&TRIP).and_then(|line| usize::try_from(*line).ok());
        let line = bound.unwrap_or(destination.line + 1);
        let place = frames.first().and_then(|frame| frame.source.as_ref());
        place.is_some_and(|(path, at)| *path == destination.path && *at as usize + 1 == line)
    }

    /// The program stopped, there or before: the breakpoints are the user's again.
    pub(super) fn end_trip(&mut self, id: SessionId, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.iter_mut().find(|session| session.id == id) else {
            return;
        };
        let Some(destination) = session.destination.take() else { return };
        session.lines.remove(&TRIP);
        let path = destination.path.clone();
        match destination.trip {
            Trip::Force => self.send_for_trip(id, Trip::Force, cx),
            _ => self.send_to(id, &Target::File(path), cx),
        }
    }

    fn send_for_trip(&mut self, id: SessionId, trip: Trip, cx: &mut Context<Self>) {
        let session = self.sessions.iter().find(|session| session.id == id);
        let file = session
            .and_then(|session| session.destination.as_ref())
            .map(|destination| Target::File(destination.path.clone()));
        let mut targets = match trip {
            Trip::Force => self.targets(),
            _ => Vec::new(),
        };
        targets.extend(file);
        targets.sort();
        targets.dedup();
        for target in &targets {
            self.send_to(id, target, cx);
        }
    }

    /// Finds the calls of the line where the program is, in the file that was compiled.
    pub(super) fn load_calls(&mut self, cx: &mut Context<Self>) {
        let generation = self.generation();
        let Some(stopped) = self.stopped_mut() else { return };
        stopped.calls.clear();
        // Only at the top of the stack: the others are already inside a call.
        let Some((path, line)) = stopped.location().cloned().filter(|_| stopped.frame == 0) else {
            stopped.finding_calls = None;
            return;
        };
        let reading = cx.background_executor().spawn(async move {
            let text = read(&path)?;
            let calls = step_targets::calls(&text, line as usize);
            Some(calls.into_iter().map(|call| place_of(&text, call)).collect::<Vec<_>>())
        });
        let finding = cx.spawn(async move |this, cx| {
            let calls = reading.await.unwrap_or_default();
            this.update(cx, |this, cx| {
                if this.generation() == generation
                    && let Some(stopped) = this.stopped_mut()
                {
                    stopped.calls = calls;
                    cx.notify();
                }
            })
            .ok();
        });
        if let Some(stopped) = self.stopped_mut() {
            stopped.finding_calls = Some(finding);
        }
    }

    /// The calls of the line where the program is: the name, and its line and UTF-16 column.
    pub fn calls(&self) -> &[(String, (u32, u32))] {
        self.stopped().map(|stopped| stopped.calls.as_slice()).unwrap_or_default()
    }

    /// File and line where the program is, 0-based.
    pub fn location(&self) -> Option<(PathBuf, u32)> {
        self.stopped()?.location().cloned()
    }
}

fn read(path: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn place_of(text: &str, call: Call) -> (String, (u32, u32)) {
    let before = text.get(..call.offset).unwrap_or_default();
    let line = before.matches('\n').count();
    let column = before.rsplit('\n').next().unwrap_or_default().encode_utf16().count();
    let number = |value: usize| u32::try_from(value).unwrap_or_default();
    (call.name, (number(line), number(column)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trip_changes_only_what_it_has_to() {
        let mine = |line| Breakpoint { id: 1, ..Breakpoint::at("/a.cs", line) };
        let file = |path: &str| Target::File(path.into());
        let adjusted = |trip, target: Target, mut points: Vec<Breakpoint>| {
            Destination { path: "/a.cs".into(), line: 4, trip }.adjust(&target, &mut points);
            points.iter().map(|point| (point.id, point.line)).collect::<Vec<_>>()
        };
        assert_eq!(adjusted(Trip::Run, file("/a.cs"), vec![mine(1), mine(4)]), [(1, 1), (TRIP, 4)]);
        assert_eq!(adjusted(Trip::Run, file("/b.cs"), vec![mine(1)]), [(1, 1)]);
        assert_eq!(adjusted(Trip::Force, file("/a.cs"), vec![mine(1)]), [(TRIP, 4)]);
        assert!(adjusted(Trip::Force, Target::Functions, vec![mine(0)]).is_empty());
    }

    #[test]
    fn places_are_in_utf16() {
        let call = Call { name: "Ler".into(), offset: "a\né👍 ".len() };
        assert_eq!(place_of("a\né👍 Ler()", call), ("Ler".into(), (1, 4)));
    }
}
