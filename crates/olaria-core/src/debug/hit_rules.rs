//! What to do when the program reaches a breakpoint. The debugger only checks the condition: the
//! hits, the filter, the message and the dependence on another breakpoint are decided here.

use std::collections::HashMap;

use super::breakpoint::{Breakpoint, BreakpointId, HitRule};

/// Where the program is, for the filters and the messages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    pub thread: i64,
    pub thread_name: String,
    pub process: i64,
    pub process_name: String,
    /// Names of the calls, the current one first.
    pub calls: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Goes on as if nothing was there.
    Skip,
    /// Writes the message, if there is one, and goes on.
    Trace,
    /// Writes the message, if there is one, and stops.
    Stop,
}

/// What happened at each breakpoint since the program started.
#[derive(Debug, Clone, Default)]
pub struct Hits {
    counts: HashMap<BreakpointId, u64>,
    values: HashMap<BreakpointId, String>,
}

impl Hits {
    pub fn count(&self, id: BreakpointId) -> u64 {
        self.counts.get(&id).copied().unwrap_or_default()
    }

    /// "Redefinir contagem".
    pub fn reset(&mut self, id: BreakpointId) {
        self.counts.remove(&id);
    }

    /// The program reached `point`. `value` is the one of the condition, for "Quando alterado".
    pub fn hit(&mut self, point: &Breakpoint, place: &Place, value: Option<&str>) -> Decision {
        if point.after.is_some_and(|other| self.count(other) == 0) {
            return Decision::Skip;
        }
        // A filter that makes no sense stops, so that its error is noticed.
        let filter = point.filter.as_deref().map(|filter| matches(filter, place));
        if filter == Some(Ok(false)) {
            return Decision::Skip;
        }
        if point.when_changed && point.condition.is_some() {
            let value = value.unwrap_or_default().to_owned();
            let last = self.values.insert(point.id, value.clone());
            // The first time there is nothing to compare with.
            if last.is_none_or(|last| last == value) {
                return Decision::Skip;
            }
        }
        let count = self.counts.entry(point.id).or_default();
        *count += 1;
        let is_enough = point.hits.is_none_or(|hits| match hits.rule {
            HitRule::Equal => *count == hits.count,
            HitRule::MultipleOf => hits.count > 0 && count.is_multiple_of(hits.count),
            HitRule::AtLeast => *count >= hits.count,
        });
        match is_enough {
            false => Decision::Skip,
            true if point.is_tracepoint() => Decision::Trace,
            true => Decision::Stop,
        }
    }
}

/// Whether a filter such as `ThreadId == 5 || ThreadName == "Fila"` holds. The error says what is
/// wrong with it.
pub fn matches(filter: &str, place: &Place) -> Result<bool, String> {
    let mut any = false;
    for option in split(filter, '|') {
        let mut all = true;
        for term in split(option, '&') {
            all &= holds(term.trim(), place)?;
        }
        any |= all;
    }
    Ok(any)
}

/// Splits at `&` or `&&`, outside quotes.
fn split(text: &str, separator: char) -> Vec<&str> {
    let mut is_quoted = false;
    let parts = text.split(move |letter: char| {
        is_quoted ^= letter == '"';
        !is_quoted && letter == separator
    });
    let mut parts: Vec<_> = parts.collect();
    // `&&` leaves an empty part in the middle.
    if parts.len() > 1 {
        parts.retain(|part| !part.is_empty());
    }
    parts
}

fn holds(term: &str, place: &Place) -> Result<bool, String> {
    let wrong = || format!("Filtro inválido: {term}");
    let (name, rest) = term.split_once(['=', '!']).ok_or_else(wrong)?;
    let is_equal = !term[name.len()..].starts_with('!');
    if !is_equal && !rest.starts_with('=') {
        return Err(wrong());
    }
    let value = rest.trim_start_matches('=').trim().trim_matches('"');
    let actual = match name.trim().to_ascii_lowercase().as_str() {
        "threadid" => place.thread.to_string(),
        "threadname" => place.thread_name.clone(),
        "processid" => place.process.to_string(),
        "processname" => place.process_name.clone(),
        _ => return Err(wrong()),
    };
    if value.is_empty() {
        return Err(wrong());
    }
    Ok((actual == value) == is_equal)
}

#[cfg(test)]
mod tests {
    use super::{super::breakpoint::HitCount, *};

    fn point(change: impl FnOnce(&mut Breakpoint)) -> Breakpoint {
        let mut point = Breakpoint { id: 1, ..Breakpoint::at("/a/B.cs", 4) };
        change(&mut point);
        point
    }

    fn decisions(point: &Breakpoint, times: usize) -> Vec<Decision> {
        let mut hits = Hits::default();
        (0..times).map(|_| hits.hit(point, &Place::default(), None)).collect()
    }

    #[test]
    fn counts_the_hits() {
        use Decision::{Skip, Stop};
        let rule = |rule, count| point(|point| point.hits = Some(HitCount { rule, count }));
        assert_eq!(decisions(&point(|_| {}), 2), [Stop, Stop]);
        assert_eq!(decisions(&rule(HitRule::Equal, 3), 4), [Skip, Skip, Stop, Skip]);
        assert_eq!(decisions(&rule(HitRule::MultipleOf, 2), 4), [Skip, Stop, Skip, Stop]);
        assert_eq!(decisions(&rule(HitRule::AtLeast, 3), 4), [Skip, Skip, Stop, Stop]);
        assert_eq!(decisions(&rule(HitRule::MultipleOf, 0), 2), [Skip, Skip]);
    }

    #[test]
    fn a_message_goes_on_unless_told_to_stop() {
        let trace = point(|point| point.message = Some("oi".into()));
        assert_eq!(decisions(&trace, 1), [Decision::Trace]);
        assert_eq!(
            decisions(&Breakpoint { stops_after_message: true, ..trace }, 1),
            [Decision::Stop]
        );
    }

    #[test]
    fn waits_for_the_other_breakpoint() {
        let mut hits = Hits::default();
        let dependent = point(|point| point.after = Some(2));
        let other = Breakpoint { id: 2, ..Breakpoint::default() };
        let place = Place::default();
        assert_eq!(hits.hit(&dependent, &place, None), Decision::Skip);
        assert_eq!(hits.count(1), 0);
        hits.hit(&other, &place, None);
        assert_eq!(hits.hit(&dependent, &place, None), Decision::Stop);
        hits.reset(2);
        assert_eq!(hits.hit(&dependent, &place, None), Decision::Skip);
    }

    #[test]
    fn stops_when_the_value_changes() {
        let mut hits = Hits::default();
        let watching = point(|point| {
            point.condition = Some("total".into());
            point.when_changed = true;
        });
        let mut at = |value| hits.hit(&watching, &Place::default(), Some(value));
        assert_eq!(["1", "1", "2", "2"].map(&mut at), {
            use Decision::{Skip, Stop};
            [Skip, Skip, Stop, Skip]
        });
    }

    #[test]
    fn filters_by_thread_and_process() {
        let place = Place {
            thread: 5,
            thread_name: "Fila & cia".into(),
            process: 40,
            process_name: "Api".into(),
            calls: Vec::new(),
        };
        for (filter, holds) in [
            ("ThreadId == 5", true),
            ("ThreadId = 6", false),
            ("threadid != 6", true),
            (r#"ThreadName == "Fila & cia" && ProcessName == "Api""#, true),
            ("ThreadId == 6 || ProcessId == 40", true),
            ("ThreadId == 5 & ProcessId == 41", false),
        ] {
            assert_eq!(matches(filter, &place), Ok(holds), "{filter}");
        }
        for filter in ["", "Thread == 5", "ThreadId > 5", "ThreadId ==", "ThreadId ! 5"] {
            assert!(matches(filter, &place).is_err(), "{filter}");
        }
    }
}
