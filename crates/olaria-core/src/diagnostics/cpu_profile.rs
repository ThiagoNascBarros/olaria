//! Where the time of the processor goes, from the file `dotnet-trace` writes for speedscope.

use std::collections::HashMap;

use serde::Deserialize;

use crate::debug::frames::readable;

/// The mark of the time in the processor. The other one, `UNMANAGED_CODE_TIME`, is mostly waiting.
const CPU: &str = "CPU_TIME";

#[derive(Deserialize)]
struct File {
    shared: Shared,
    profiles: Vec<Thread>,
}

#[derive(Deserialize)]
struct Shared {
    frames: Vec<Frame>,
}

#[derive(Deserialize)]
struct Frame {
    name: String,
}

#[derive(Deserialize)]
struct Thread {
    #[serde(default)]
    events: Vec<Event>,
}

#[derive(Deserialize)]
struct Event {
    /// `O` when the call starts and `C` when it ends.
    #[serde(rename = "type")]
    kind: String,
    frame: usize,
    at: f64,
}

/// A function and its time, in milliseconds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Function {
    pub name: String,
    /// The assembly it is in.
    pub module: String,
    /// In its own code.
    pub own: f64,
    /// Counting what it called.
    pub total: f64,
}

/// A call, with the ones it made.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Call {
    pub function: Function,
    pub children: Vec<Call>,
    /// Whether it is in the path that uses the most time.
    pub is_hot: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CpuProfile {
    /// Milliseconds of processor, of every thread.
    pub total: f64,
    /// Those that use the most time themselves come first.
    pub functions: Vec<Function>,
    pub calls: Vec<Call>,
}

/// A call while the file is read.
#[derive(Default)]
struct Node {
    own: f64,
    children: Vec<(usize, Node)>,
}

impl Node {
    fn child(&mut self, frame: usize) -> &mut Self {
        let at = self.children.iter().position(|(it, _)| *it == frame);
        let at = at.unwrap_or_else(|| {
            self.children.push((frame, Self::default()));
            self.children.len() - 1
        });
        &mut self.children[at].1
    }

    fn add(&mut self, path: &[usize], time: f64) {
        match path.split_first() {
            Some((frame, rest)) => self.child(*frame).add(rest, time),
            None => self.own += time,
        }
    }
}

impl CpuProfile {
    pub fn parse(text: &str) -> Result<Self, String> {
        let file: File = serde_json::from_str(text).map_err(|error| error.to_string())?;
        let frames: Vec<_> = file.shared.frames.iter().map(|frame| frame.name.as_str()).collect();
        let is_shown = |frame: &usize| frames.get(*frame).is_some_and(|name| name.contains('!'));
        let mut root = Node::default();
        for thread in &file.profiles {
            let mut stack: Vec<usize> = Vec::new();
            let mut last = 0.;
            for event in &thread.events {
                let top = stack.last().and_then(|frame| frames.get(*frame));
                if top == Some(&CPU) {
                    let path: Vec<_> = stack.iter().copied().filter(is_shown).collect();
                    root.add(&path, event.at - last);
                }
                last = event.at;
                match event.kind.as_str() {
                    "O" => stack.push(event.frame),
                    _ => _ = stack.pop(),
                }
            }
        }
        let functions: Vec<_> = frames.iter().map(|name| function(name)).collect();
        let mut profile = Self::default();
        let mut totals = HashMap::new();
        profile.calls = calls(&root, &functions, &mut Vec::new(), &mut totals);
        profile.total = profile.calls.iter().map(|call| call.function.total).sum();
        profile.functions = totals.into_values().collect();
        profile.functions.sort_by(|a, b| {
            b.own.total_cmp(&a.own).then(b.total.total_cmp(&a.total)).then(a.name.cmp(&b.name))
        });
        mark_hot(&mut profile.calls);
        Ok(profile)
    }

    /// The part of the whole, as a percentage.
    pub fn share(&self, time: f64) -> f64 {
        if self.total > 0. { 100. * time / self.total } else { 0. }
    }
}

/// The calls that used some time, the longest first. `above` has the calls around these ones.
fn calls(
    node: &Node,
    functions: &[Function],
    above: &mut Vec<usize>,
    totals: &mut HashMap<usize, Function>,
) -> Vec<Call> {
    let mut found = Vec::new();
    for (frame, child) in &node.children {
        let Some(function) = functions.get(*frame) else { continue };
        let is_inside_itself = above.contains(frame);
        above.push(*frame);
        let children = calls(child, functions, above, totals);
        above.pop();
        let total = child.own + children.iter().map(|call| call.function.total).sum::<f64>();
        if total <= 0. {
            continue;
        }
        let sum = totals.entry(*frame).or_insert_with(|| function.clone());
        sum.own += child.own;
        // The outer call already counts this time.
        if !is_inside_itself {
            sum.total += total;
        }
        let function = Function { own: child.own, total, ..function.clone() };
        found.push(Call { function, children, is_hot: false });
    }
    found.sort_by(|a, b| b.function.total.total_cmp(&a.function.total));
    found
}

/// Goes down by the longest call while it explains most of the time of the one above.
fn mark_hot(calls: &mut [Call]) {
    let Some(first) = calls.first_mut() else { return };
    first.is_hot = true;
    let is_mostly_below =
        first.children.first().is_some_and(|it| it.function.total >= first.function.total / 2.);
    if is_mostly_below {
        mark_hot(&mut first.children);
    }
}

/// `L!Loja.Forno.Lento(int32,class System.String)` is `Loja.Forno.Lento(int, string)`.
fn function(raw: &str) -> Function {
    let (module, name) = raw.split_once('!').unwrap_or(("", raw));
    let name = name.replace('+', ".");
    let (name, parameters) = match name.rfind('(') {
        Some(at) => (name[..at].to_owned(), name[at..].trim_matches(['(', ')']).to_owned()),
        None => (name, String::new()),
    };
    let parameters: Vec<_> = split_types(&parameters).iter().map(|it| type_name(it)).collect();
    let name = readable(&format!("{name}({})", parameters.join(", ")));
    Function { name, module: module.to_owned(), own: 0., total: 0. }
}

/// Splits at the commas that are not inside a generic type.
fn split_types(text: &str) -> Vec<&str> {
    let (mut depth, mut start) = (0, 0);
    let mut parts = Vec::new();
    for (at, letter) in text.char_indices() {
        match letter {
            '<' => depth += 1,
            '>' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    if start < text.len() {
        parts.push(&text[start..]);
    }
    parts
}

fn type_name(raw: &str) -> String {
    let raw = raw.trim();
    let name = raw.strip_prefix("value class ").or(raw.strip_prefix("class ")).unwrap_or(raw);
    let (name, suffix) = match name.find(['[', '&', '*']) {
        Some(at) => name.split_at(at),
        None => (name, ""),
    };
    let known = match name {
        "System.String" => "string",
        "System.Object" => "object",
        "int32" => "int",
        "int64" => "long",
        "int16" => "short",
        "uint8" | "unsigned int8" => "byte",
        "unsigned int32" => "uint",
        "unsigned int64" => "ulong",
        "float64" => "double",
        "float32" => "float",
        // The parameters show only the last name, as in the stack.
        other if !other.contains('<') => other.rsplit('.').next().unwrap_or(other),
        other => other,
    };
    format!("{known}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `dotnet-trace` 11 writes, cut short.
    const FILE: &str = r#"{"exporter": "TraceEvent", "shared": {"frames": [
        {"name": "Process64 L (10378) Args: /L.dll"}, {"name": "Threads"},
        {"name": "Thread (10378)"},
        {"name": "L!Program.\u003cMain\u003e$(class System.String[])"},
        {"name": "System.Private.CoreLib!System.Threading.Thread.Sleep(int32)"},
        {"name": "UNMANAGED_CODE_TIME"},
        {"name": "L!Loja.Forno.Processar(int32)"},
        {"name": "L!Loja.Forno.Lento(int32,class System.String)"},
        {"name": "CPU_TIME"}]},
      "profiles": [{"type": "evented", "events": [
        {"type": "O", "frame": 0, "at": 0}, {"type": "O", "frame": 1, "at": 0},
        {"type": "O", "frame": 2, "at": 0}, {"type": "O", "frame": 3, "at": 0},
        {"type": "O", "frame": 4, "at": 0}, {"type": "O", "frame": 5, "at": 0},
        {"type": "C", "frame": 5, "at": 20}, {"type": "C", "frame": 4, "at": 20},
        {"type": "O", "frame": 6, "at": 20}, {"type": "O", "frame": 8, "at": 20},
        {"type": "C", "frame": 8, "at": 22}, {"type": "O", "frame": 7, "at": 22},
        {"type": "O", "frame": 8, "at": 22}, {"type": "C", "frame": 8, "at": 30},
        {"type": "C", "frame": 7, "at": 30}, {"type": "C", "frame": 6, "at": 30}]}]}"#;

    #[test]
    fn only_the_time_of_the_processor_counts() {
        let profile = CpuProfile::parse(FILE).unwrap();
        assert_eq!(profile.total, 10.);
        let rows: Vec<_> =
            profile.functions.iter().map(|it| (it.name.as_str(), it.own, it.total)).collect();
        assert_eq!(
            rows,
            [
                ("Loja.Forno.Lento(int, string)", 8., 8.),
                ("Loja.Forno.Processar(int)", 2., 10.),
                ("Program.Main(string[])", 0., 10.),
            ]
        );
        assert_eq!(profile.functions[0].module, "L");
        assert_eq!(profile.share(8.), 80.);
        let main = &profile.calls[0];
        let slow = &main.children[0].children[0];
        assert!(main.is_hot && main.children[0].is_hot && slow.is_hot);
        assert_eq!(slow.function.own, 8.);
        // Sleeping is not in the tree.
        assert_eq!(main.children.len(), 1);
    }

    #[test]
    fn a_function_inside_itself_counts_once() {
        let file = r#"{"shared": {"frames": [{"name": "L!A.B()"}, {"name": "CPU_TIME"}]},
          "profiles": [{"events": [
            {"type": "O", "frame": 0, "at": 0}, {"type": "O", "frame": 0, "at": 0},
            {"type": "O", "frame": 1, "at": 0}, {"type": "C", "frame": 1, "at": 5},
            {"type": "C", "frame": 0, "at": 5}, {"type": "C", "frame": 0, "at": 5}]}]}"#;
        let profile = CpuProfile::parse(file).unwrap();
        assert_eq!((profile.functions[0].own, profile.functions[0].total), (5., 5.));
        assert!(CpuProfile::parse("{}").is_err());
    }

    #[test]
    fn names_as_in_the_code() {
        for (raw, shown) in [
            ("L!Fila+<LerAsync>d__7.MoveNext()", "Fila.LerAsync()"),
            ("L!Loja.X+<>c.<Total>b__4_0(value class Item)", "Loja.X.Total.(lambda)(Item)"),
            ("L!A.B(class List`1<int32,class C>,bool)", "A.B(List`1<int32,class C>, bool)"),
        ] {
            assert_eq!(function(raw).name, shown);
        }
    }
}
