//! The counters .NET keeps while a program runs, as `dotnet-counters` writes them.

use std::sync::LazyLock;

use regex::Regex;

/// The ones shown, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counter {
    Cpu,
    Heap,
    Allocations,
    Collections(u8),
    Pause,
    Threads,
    Queue,
    Exceptions,
}

/// What each counter is called here, in .NET 9 or newer and in the older ones.
const COUNTERS: [(Counter, &str, &str, &str); 10] = [
    (Counter::Cpu, "CPU (%)", "dotnet.process.cpu.time", "CPU Usage (%)"),
    (Counter::Heap, "Tamanho do heap (MB)", "dotnet.gc.last_collection.heap.size", "GC Heap Size"),
    (Counter::Allocations, "Alocações (MB/s)", "dotnet.gc.heap.total_allocated", "Allocation Rate"),
    (Counter::Collections(0), "Coletas de geração 0", "dotnet.gc.collections", "Gen 0 GC Count"),
    (Counter::Collections(1), "Coletas de geração 1", "dotnet.gc.collections", "Gen 1 GC Count"),
    (Counter::Collections(2), "Coletas de geração 2", "dotnet.gc.collections", "Gen 2 GC Count"),
    (Counter::Pause, "Tempo em coletas (%)", "dotnet.gc.pause.time", "% Time in GC since last GC"),
    (
        Counter::Threads,
        "Threads do pool",
        "dotnet.thread_pool.thread.count",
        "ThreadPool Thread Count",
    ),
    (
        Counter::Queue,
        "Fila do pool de threads",
        "dotnet.thread_pool.queue.length",
        "ThreadPool Queue Length",
    ),
    (Counter::Exceptions, "Exceções", "dotnet.exceptions", "Exception Count"),
];

const MEGABYTE: f64 = 1024. * 1024.;

/// One value of the file.
#[derive(Debug, Clone, PartialEq)]
struct Event {
    moment: String,
    name: String,
    tags: String,
    value: f64,
}

static EVENT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r#""timestamp": "([^"]*)",[^{]*?"name": "([^"]*)",\s*"tags": "([^"]*)".*?"value": ([-+.\deE]+) *\}"#,
    )
    .ok()
});

/// The counters so far.
#[derive(Debug, Clone, Default)]
pub struct Counters {
    /// What was not a whole event yet.
    rest: String,
    values: Vec<(Counter, f64)>,
    /// The parts of the ones that come in pieces, such as one size for each generation.
    parts: Vec<(Counter, String, f64)>,
    processors: f64,
}

impl Counters {
    /// Reads more of the file. Returns how many garbage collections there were since the last one.
    pub fn read(&mut self, text: &str) -> u32 {
        self.rest.push_str(text);
        let Some(pattern) = EVENT.as_ref() else { return 0 };
        let mut events = Vec::new();
        let mut end = 0;
        for found in pattern.captures_iter(&self.rest) {
            end = found.get(0).map_or(end, |whole| whole.end());
            let part = |index: usize| found.get(index).map_or("", |it| it.as_str()).to_owned();
            let Ok(value) = part(4).parse() else { continue };
            events.push(Event { moment: part(1), name: part(2), tags: part(3), value });
        }
        self.rest.drain(..end);
        let before = self.collections();
        events.iter().for_each(|event| self.apply(event));
        (self.collections() - before).max(0.) as u32
    }

    fn apply(&mut self, event: &Event) {
        if event.name.starts_with("dotnet.process.cpu.count") {
            self.processors = event.value;
        }
        for (counter, _, new, old) in COUNTERS {
            let is_new = event.name.starts_with(new);
            if !is_new && !event.name.starts_with(old) {
                continue;
            }
            let value = event.value;
            match counter {
                Counter::Collections(generation) => {
                    if is_new && !event.tags.ends_with(&format!("gen{generation}")) {
                        continue;
                    }
                    self.add(counter, value);
                }
                Counter::Exceptions => self.add(counter, value),
                // The new ones tell how much they changed.
                Counter::Threads | Counter::Queue if is_new => self.add(counter, value),
                Counter::Threads | Counter::Queue => self.set(counter, value),
                Counter::Cpu if is_new => {
                    let share = 100. * value / self.processors.max(1.);
                    self.set_part(counter, &event.tags, share);
                }
                Counter::Heap if is_new => self.set_part(counter, &event.tags, value / MEGABYTE),
                Counter::Allocations => self.set(counter, value / MEGABYTE),
                Counter::Pause if is_new => self.set(counter, 100. * value),
                Counter::Cpu | Counter::Heap | Counter::Pause => self.set(counter, value),
            }
        }
    }

    fn set(&mut self, counter: Counter, value: f64) {
        match self.values.iter_mut().find(|(it, _)| *it == counter) {
            Some((_, old)) => *old = value,
            None => self.values.push((counter, value)),
        }
    }

    fn add(&mut self, counter: Counter, value: f64) {
        let before = self.value(counter).unwrap_or_default();
        self.set(counter, before + value);
    }

    fn set_part(&mut self, counter: Counter, part: &str, value: f64) {
        match self.parts.iter_mut().find(|(it, name, _)| *it == counter && name == part) {
            Some((.., old)) => *old = value,
            None => self.parts.push((counter, part.to_owned(), value)),
        }
        let parts = self.parts.iter().filter(|(it, ..)| *it == counter);
        let total = parts.map(|(.., value)| value).sum();
        self.set(counter, total);
    }

    pub fn value(&self, counter: Counter) -> Option<f64> {
        self.values.iter().find(|(it, _)| *it == counter).map(|(_, value)| *value)
    }

    fn collections(&self) -> f64 {
        // A collection of a generation also counts in the ones below it.
        self.value(Counter::Collections(0)).unwrap_or_default()
    }

    /// The names and the values, for the ones the program has.
    pub fn rows(&self) -> Vec<(&'static str, String)> {
        let row = |(counter, label, ..): (Counter, &'static str, _, _)| {
            let value = self.value(counter)?;
            let shown = match counter {
                Counter::Cpu | Counter::Heap | Counter::Allocations | Counter::Pause => {
                    format!("{value:.1}").replace('.', ",")
                }
                _ => format!("{:.0}", value.max(0.)),
            };
            Some((label, shown))
        };
        COUNTERS.into_iter().filter_map(row).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(name: &str, tags: &str, value: &str) -> String {
        format!(
            "{{ \"timestamp\": \"2026-12-23T16:59:51.00+00:00\",  \"provider\": \"System.Runtime\",  \
             \"name\": \"{name}\",  \"tags\": \"{tags}\",  \"counterType\": \"Metric\",  \
             \"meterTags\": \"\",  \"instrumentTags\": \"\",  \"value\": {value} }},"
        )
    }

    #[test]
    fn reads_the_events_as_they_arrive() {
        let mut text = "{ \"TargetProcess\": \"L\", \"Events\": [".to_owned();
        for (name, tags, value) in [
            ("dotnet.process.cpu.count ({cpu})", "", "4"),
            ("dotnet.process.cpu.time (s / 1 sec)", "cpu.mode=user", "0.5"),
            ("dotnet.process.cpu.time (s / 1 sec)", "cpu.mode=system", "0.1"),
            ("dotnet.gc.last_collection.heap.size (By)", "gc.heap.generation=gen0", "1048576"),
            ("dotnet.gc.last_collection.heap.size (By)", "gc.heap.generation=loh", "2097152"),
            ("dotnet.gc.collections ({collection} / 1 sec)", "gc.heap.generation=gen0", "2"),
            ("dotnet.gc.collections ({collection} / 1 sec)", "gc.heap.generation=gen2", "1"),
            ("dotnet.thread_pool.queue.length ({work_item} / 1 sec)", "", "3"),
            ("dotnet.thread_pool.queue.length ({work_item} / 1 sec)", "", "-1"),
        ] {
            text.push_str(&event(name, tags, value));
        }
        let mut counters = Counters::default();
        // The file is written in pieces that do not end where an event does.
        let middle = text.len() / 2;
        let collections = counters.read(&text[..middle]) + counters.read(&text[middle..]);
        assert_eq!(collections, 2);
        assert_eq!(
            counters.rows(),
            [
                ("CPU (%)", "15,0".to_owned()),
                ("Tamanho do heap (MB)", "3,0".into()),
                ("Coletas de geração 0", "2".into()),
                ("Coletas de geração 2", "1".into()),
                ("Fila do pool de threads", "2".into()),
            ]
        );
        let more = event("dotnet.gc.collections ({collection})", "gc.heap.generation=gen0", "1");
        assert_eq!(counters.read(&more), 1);
    }

    #[test]
    fn the_names_before_net_9() {
        let mut counters = Counters::default();
        counters.read(&event("CPU Usage (%)", "", "12.44"));
        counters.read(&event("GC Heap Size (MB)", "", "53.9"));
        counters.read(&event("Gen 0 GC Count (Count / 1 sec)", "", "1"));
        let rows = counters.rows();
        assert_eq!(rows[0], ("CPU (%)", "12,4".to_owned()));
        assert_eq!(rows[1].1, "53,9");
        assert_eq!(rows[2], ("Coletas de geração 0", "1".to_owned()));
    }
}
