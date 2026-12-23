//! Breakpoints, which keep existing while the program is stopped and the file is closed.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Tells the breakpoints apart, also in the saved file. `0` is one not numbered yet.
pub type BreakpointId = u64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Breakpoint {
    pub id: BreakpointId,
    /// Empty in a function breakpoint.
    pub path: PathBuf,
    /// 0-based.
    pub line: usize,
    /// Stops at the start of the functions with this name, such as `Pedido.Calcular`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    pub enabled: bool,
    /// Only stops when this expression is true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    /// Stops when the value of the condition is not the one of the last time.
    #[serde(skip_serializing_if = "is_false")]
    pub when_changed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hits: Option<HitCount>,
    /// Only stops in some threads or processes, such as `ThreadId == 5`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// Message to write in "Saída", with `{expressions}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Whether it also stops after writing the message.
    #[serde(skip_serializing_if = "is_false")]
    pub stops_after_message: bool,
    /// Only works after this other one was hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<BreakpointId>,
    /// Goes away after stopping once.
    #[serde(skip_serializing_if = "is_false")]
    pub temporary: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "the signature serde asks for")]
fn is_false(value: &bool) -> bool {
    !value
}

impl Default for Breakpoint {
    fn default() -> Self {
        Self {
            id: 0,
            path: PathBuf::new(),
            line: 0,
            function: None,
            enabled: true,
            condition: None,
            when_changed: false,
            hits: None,
            filter: None,
            message: None,
            stops_after_message: false,
            after: None,
            temporary: false,
            labels: Vec::new(),
        }
    }
}

/// When the number of hits is enough to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HitCount {
    pub rule: HitRule,
    pub count: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HitRule {
    #[default]
    Equal,
    MultipleOf,
    AtLeast,
}

impl HitRule {
    pub const ALL: [Self; 3] = [Self::Equal, Self::MultipleOf, Self::AtLeast];

    pub fn label(self) -> &'static str {
        match self {
            Self::Equal => "É igual a",
            Self::MultipleOf => "É múltiplo de",
            Self::AtLeast => "É maior ou igual a",
        }
    }
}

/// How a breakpoint is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Plain,
    /// Something decides whether it stops.
    Conditional,
    /// Writes a message and goes on.
    Tracepoint,
    Disabled,
}

impl Breakpoint {
    pub fn at(path: impl Into<PathBuf>, line: usize) -> Self {
        Self { path: path.into(), line, ..Self::default() }
    }

    pub fn of_function(name: impl Into<String>) -> Self {
        Self { function: Some(name.into()), ..Self::default() }
    }

    /// Writes a message and does not stop.
    pub fn is_tracepoint(&self) -> bool {
        self.message.is_some() && !self.stops_after_message
    }

    pub fn glyph(&self) -> Glyph {
        let decides = self.condition.is_some() || self.hits.is_some() || self.filter.is_some();
        match self {
            _ if !self.enabled => Glyph::Disabled,
            _ if self.is_tracepoint() => Glyph::Tracepoint,
            _ if decides || self.after.is_some() => Glyph::Conditional,
            _ => Glyph::Plain,
        }
    }

    /// The condition the debugger itself checks. Whether a value changed is for Olaria to tell.
    pub fn sent_condition(&self) -> &str {
        self.condition.as_deref().filter(|_| !self.when_changed).unwrap_or_default()
    }

    /// Whether the debugger alone decides that it stops.
    pub fn is_simple(&self) -> bool {
        let is_quiet = self.message.is_some() || self.hits.is_some() || self.filter.is_some();
        !is_quiet && !self.when_changed && self.after.is_none() && !self.temporary
    }

    /// The name in the list, such as `Program.cs, linha 7`.
    pub fn name(&self) -> String {
        if let Some(function) = &self.function {
            return function.clone();
        }
        let file = self.path.file_name().unwrap_or_default().to_string_lossy();
        format!("{file}, linha {}", self.line + 1)
    }

    /// What decides whether it stops, in words.
    pub fn conditions(&self) -> String {
        let condition = self.condition.as_ref().map(|condition| match self.when_changed {
            true => format!("{condition} mudou"),
            false => condition.clone(),
        });
        let parts = [condition, self.filter.clone()];
        parts.into_iter().flatten().collect::<Vec<_>>().join(" e ")
    }

    /// The rule of the hits, in words, and how many there were.
    pub fn hit_label(&self, hits: u64) -> String {
        let rule = match self.hits {
            None => "sempre".to_owned(),
            Some(HitCount { rule: HitRule::Equal, count }) => format!("igual a {count}"),
            Some(HitCount { rule: HitRule::MultipleOf, count }) => format!("múltiplo de {count}"),
            Some(HitCount { rule: HitRule::AtLeast, count }) => format!("a partir de {count}"),
        };
        format!("{rule} ({hits})")
    }

    /// Whether every word of the search is in the name, the condition or a label.
    pub fn matches(&self, search: &str) -> bool {
        let message = self.message.as_deref().unwrap_or_default();
        let row =
            format!("{} {} {message} {}", self.name(), self.conditions(), self.labels.join(" "));
        let row = row.to_lowercase();
        search.to_lowercase().split_whitespace().all(|word| row.contains(word))
    }
}

/// Where the code that was at `line` is after an edit.
pub fn line_after_edit(old: &str, new: &str, line: usize) -> usize {
    let (before, after) = (old.split('\n').count(), new.split('\n').count());
    let mut pairs = old.split('\n').zip(new.split('\n'));
    let mut changed = pairs.by_ref().take_while(|(old, new)| old == new).count();
    let (old_line, new_line) =
        (old.split('\n').nth(changed), new.split('\n').nth(changed).unwrap_or_default());
    // Enter in the middle or at the end of a line leaves its start where it was.
    if !new_line.trim().is_empty() && old_line.is_some_and(|old| old.starts_with(new_line)) {
        changed += 1;
    }
    if line < changed {
        return line;
    }
    let moved = (line + after).saturating_sub(before);
    moved.max(changed).min(after - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_breakpoint_saved_before_the_new_fields_still_loads() {
        let old = r#"{"path": "/a/B.cs", "line": 4, "condition": "x > 1"}"#;
        let point: Breakpoint = serde_json::from_str(old).unwrap();
        let expected =
            Breakpoint { condition: Some("x > 1".into()), ..Breakpoint::at("/a/B.cs", 4) };
        assert_eq!(point, expected);
        assert!(point.enabled && point.is_simple());
    }

    #[test]
    fn the_drawing_and_the_words_follow_the_settings() {
        let point = Breakpoint::at("/a/Program.cs", 6);
        assert_eq!(point.glyph(), Glyph::Plain);
        assert_eq!(
            (point.name().as_str(), point.hit_label(3).as_str()),
            ("Program.cs, linha 7", "sempre (3)")
        );
        let hits = Some(HitCount { rule: HitRule::MultipleOf, count: 2 });
        let conditional =
            Breakpoint { hits, filter: Some("ThreadId == 5".into()), ..point.clone() };
        assert_eq!(conditional.glyph(), Glyph::Conditional);
        assert_eq!(conditional.conditions(), "ThreadId == 5");
        assert_eq!(conditional.hit_label(4), "múltiplo de 2 (4)");
        let trace = Breakpoint { message: Some("oi".into()), ..conditional };
        assert_eq!(trace.glyph(), Glyph::Tracepoint);
        let off = Breakpoint { enabled: false, labels: vec!["Entrada".into()], ..trace };
        assert_eq!(off.glyph(), Glyph::Disabled);
        assert!(off.matches("entrada 7") && !off.matches("saída"));
        assert_eq!(Breakpoint::of_function("Pedido.Calcular").name(), "Pedido.Calcular");
    }

    #[test]
    fn breakpoints_follow_their_line() {
        let text = "a\nbb\nc\nd";
        // New line before, at the start of the line itself, in its middle and after.
        assert_eq!(line_after_edit(text, "a\n\nbb\nc\nd", 1), 2);
        assert_eq!(line_after_edit(text, "a\nb\nb\nc\nd", 1), 1);
        assert_eq!(line_after_edit(text, "a\nb\nb\nc\nd", 2), 3);
        assert_eq!(line_after_edit(text, "a\nbb\nc\n\nd", 1), 1);
        // Lines deleted before and on top of the breakpoint.
        assert_eq!(line_after_edit(text, "bb\nc\nd", 2), 1);
        assert_eq!(line_after_edit(text, "a\nc\nd", 1), 1);
        assert_eq!(line_after_edit(text, "a", 3), 0);
    }
}
