//! JSON Schema for completions, hints and checking, used by JSON and YAML. Covers what the
//! common schemas use (types, `enum`, `const`, `required`, properties, items, `$ref`,
//! `allOf`/`anyOf`/`oneOf`, `if`/`then`/`else`, limits and patterns), with messages in Portuguese.

use std::collections::HashMap;

use serde_json::Value as Json;

use super::{DataProblem, Member, Node, Segment, Suggestion, SuggestionKind, Value};

/// Deeper than this, references are not followed (a schema can refer to itself).
const MAX_DEPTH: usize = 24;
/// Problems reported at most per file.
const MAX_PROBLEMS: usize = 200;

static ANY: Json = Json::Bool(true);

pub struct Schema {
    root: Json,
    patterns: std::sync::Mutex<HashMap<String, Option<regex::Regex>>>,
}

impl Schema {
    pub fn new(root: Json) -> Self {
        Self { root, patterns: Default::default() }
    }

    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok().map(Self::new)
    }

    /// Follows `$ref` inside the schema. A reference to another file counts as "anything".
    fn resolve<'a>(&'a self, mut schema: &'a Json) -> &'a Json {
        for _ in 0..MAX_DEPTH {
            let Some(reference) = schema.get("$ref").and_then(Json::as_str) else { return schema };
            let Some(pointer) = reference.strip_prefix('#') else { return &ANY };
            let pointer = pointer.replace("~1", "/").replace("~0", "~");
            let pointer = percent_decode(&pointer);
            match self.root.pointer(&pointer) {
                Some(target) => schema = target,
                None => return &ANY,
            }
        }
        schema
    }

    /// The schema and its `allOf`, `anyOf` and `oneOf` branches, all resolved.
    fn expand<'a>(&'a self, schema: &'a Json, out: &mut Vec<&'a Json>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let schema = self.resolve(schema);
        out.push(schema);
        for key in ["allOf", "anyOf", "oneOf"] {
            for branch in schema.get(key).and_then(Json::as_array).into_iter().flatten() {
                self.expand(branch, out, depth + 1);
            }
        }
        for key in ["then", "else"] {
            if let Some(branch) = schema.get(key) {
                self.expand(branch, out, depth + 1);
            }
        }
    }

    fn matches_pattern(&self, pattern: &str, text: &str) -> Option<bool> {
        let mut patterns = self.patterns.lock().ok()?;
        let regex =
            patterns.entry(pattern.to_owned()).or_insert_with(|| regex::Regex::new(pattern).ok());
        regex.as_ref().map(|regex| regex.is_match(text))
    }

    /// The schemas a value at `path` must follow.
    pub fn at(&self, path: &[Segment]) -> Vec<&Json> {
        let mut current = Vec::new();
        self.expand(&self.root, &mut current, 0);
        for segment in path {
            let mut next = Vec::new();
            for schema in &current {
                for child in self.children(schema, segment) {
                    self.expand(child, &mut next, 0);
                }
            }
            if next.is_empty() {
                return next;
            }
            current = next;
        }
        current
    }

    fn children<'a>(&'a self, schema: &'a Json, segment: &Segment) -> Vec<&'a Json> {
        match segment {
            Segment::Key(key) => {
                if let Some(child) =
                    schema.get("properties").and_then(|properties| properties.get(key))
                {
                    return vec![child];
                }
                let mut found: Vec<&Json> = schema
                    .get("patternProperties")
                    .and_then(Json::as_object)
                    .into_iter()
                    .flatten()
                    .filter(|(pattern, _)| self.matches_pattern(pattern, key) == Some(true))
                    .map(|(_, child)| child)
                    .collect();
                if found.is_empty()
                    && let Some(additional) =
                        schema.get("additionalProperties").filter(|value| value.is_object())
                {
                    found.push(additional);
                }
                found
            }
            Segment::Index(ix) => {
                let tuple = schema
                    .get("prefixItems")
                    .or_else(|| schema.get("items").filter(|items| items.is_array()));
                if let Some(item) = tuple.and_then(Json::as_array).and_then(|items| items.get(*ix))
                {
                    return vec![item];
                }
                match schema.get("items") {
                    Some(items) if items.is_object() => vec![items],
                    _ => schema
                        .get("additionalItems")
                        .filter(|value| value.is_object())
                        .into_iter()
                        .collect(),
                }
            }
        }
    }

    /// The keys that can go in the object at `path`, minus those it has.
    pub fn properties(
        &self,
        path: &[Segment],
        existing: &[String],
        quote: bool,
    ) -> Vec<Suggestion> {
        let mut seen = existing.to_vec();
        let mut items = Vec::new();
        for schema in self.at(path) {
            let Some(properties) = schema.get("properties").and_then(Json::as_object) else {
                continue;
            };
            for (name, child) in properties {
                if seen.contains(name) {
                    continue;
                }
                seen.push(name.clone());
                let child = self.resolve(child);
                let insert = match quote {
                    true => format!("\"{name}\": "),
                    false => format!("{name}: "),
                };
                items.push(Suggestion {
                    label: name.clone(),
                    insert,
                    kind: SuggestionKind::Property,
                    detail: type_label(child),
                    documentation: description(child),
                });
            }
        }
        items
    }

    /// The values the schema lists for `path`: `enum`, `const` and booleans.
    pub fn values(&self, path: &[Segment], quote: bool) -> Vec<Suggestion> {
        let mut items: Vec<Suggestion> = Vec::new();
        let mut push = |value: &Json, documentation: Option<String>| {
            let label = match value {
                Json::String(text) => text.clone(),
                other => other.to_string(),
            };
            if items.iter().any(|item| item.label == label) {
                return;
            }
            let insert = match (value, quote) {
                (Json::String(text), true) => format!("\"{text}\""),
                _ => label.clone(),
            };
            items.push(Suggestion {
                label,
                insert,
                kind: SuggestionKind::Value,
                detail: None,
                documentation,
            });
        };
        for schema in self.at(path) {
            let descriptions = schema.get("enumDescriptions").and_then(Json::as_array);
            for (ix, value) in
                schema.get("enum").and_then(Json::as_array).into_iter().flatten().enumerate()
            {
                let documentation = descriptions.and_then(|all| all.get(ix)).and_then(Json::as_str);
                push(value, documentation.map(str::to_owned));
            }
            if let Some(value) = schema.get("const") {
                push(value, description(schema));
            }
            if types_of(schema).contains(&"boolean") {
                push(&Json::Bool(true), None);
                push(&Json::Bool(false), None);
            }
        }
        items
    }

    /// The description of what is at `path`, for the hint.
    pub fn description(&self, path: &[Segment]) -> Option<String> {
        self.at(path).into_iter().find_map(description)
    }

    /// Checks `node` against the schema. Problems are warnings, as in Visual Studio.
    pub fn validate(&self, node: &Node) -> Vec<DataProblem> {
        let mut problems = Vec::new();
        self.check(&self.root, node, &mut problems, 0);
        problems.truncate(MAX_PROBLEMS);
        problems.sort_by_key(|problem| problem.range.start);
        problems.dedup();
        problems
    }

    fn check(&self, schema: &Json, node: &Node, problems: &mut Vec<DataProblem>, depth: usize) {
        if depth > MAX_DEPTH * 4 || problems.len() >= MAX_PROBLEMS {
            return;
        }
        let schema = self.resolve(schema);
        let Json::Object(_) = schema else {
            if schema == &Json::Bool(false) {
                problems.push(DataProblem::warning(node.span.clone(), "Valor não permitido aqui."));
            }
            return;
        };
        let warn = |problems: &mut Vec<DataProblem>, message: String| {
            problems.push(DataProblem::warning(node.span.clone(), message));
        };
        let types = types_of(schema);
        if !types.is_empty() && !types.iter().any(|name| node.value.is_type(name)) {
            let names: Vec<_> = types.iter().map(|name| type_name(name)).collect();
            return warn(problems, format!("Tipo errado: era esperado {}.", names.join(" ou ")));
        }
        if let Some(values) = schema.get("enum").and_then(Json::as_array) {
            let value = node.value.to_json();
            if !values.contains(&value) {
                let shown: Vec<_> = values.iter().take(8).map(Json::to_string).collect();
                let more = if values.len() > 8 { ", ..." } else { "" };
                warn(
                    problems,
                    format!("Valor não permitido. Valores aceitos: {}{more}.", shown.join(", ")),
                );
            }
        }
        if let Some(expected) = schema.get("const")
            && node.value.to_json() != *expected
        {
            warn(problems, format!("O valor deve ser {expected}."));
        }
        self.check_limits(schema, node, problems);
        for key in ["allOf"] {
            for branch in schema.get(key).and_then(Json::as_array).into_iter().flatten() {
                self.check(branch, node, problems, depth + 1);
            }
        }
        for key in ["anyOf", "oneOf"] {
            if let Some(branches) = schema.get(key).and_then(Json::as_array) {
                self.check_any(branches, node, problems, depth);
            }
        }
        if let Some(condition) = schema.get("if") {
            let mut found = Vec::new();
            self.check(condition, node, &mut found, depth + 1);
            let branch = if found.is_empty() { schema.get("then") } else { schema.get("else") };
            if let Some(branch) = branch {
                self.check(branch, node, problems, depth + 1);
            }
        }
        match &node.value {
            Value::Object(members) => self.check_object(schema, node, members, problems, depth),
            Value::Array(items) => {
                for (ix, item) in items.iter().enumerate() {
                    for child in self.children(schema, &Segment::Index(ix)) {
                        self.check(child, item, problems, depth + 1);
                    }
                }
            }
            _ => {}
        }
    }

    /// Fine if one branch passes. Otherwise, the problems of the branch that fits best.
    fn check_any(
        &self,
        branches: &[Json],
        node: &Node,
        problems: &mut Vec<DataProblem>,
        depth: usize,
    ) {
        let mut best: Option<Vec<DataProblem>> = None;
        for branch in branches {
            let mut found = Vec::new();
            self.check(branch, node, &mut found, depth + 1);
            if found.is_empty() {
                return;
            }
            // A branch whose type matches explains the problem better than one that does not.
            let typed = types_of(self.resolve(branch)).iter().any(|name| node.value.is_type(name));
            let better = match &best {
                None => true,
                Some(current) => {
                    typed
                        && (found.len() < current.len()
                            || current
                                .iter()
                                .any(|problem| problem.message.starts_with("Tipo errado")))
                }
            };
            if better {
                best = Some(found);
            }
        }
        problems.extend(best.unwrap_or_default());
    }

    fn check_object(
        &self,
        schema: &Json,
        node: &Node,
        members: &[Member],
        problems: &mut Vec<DataProblem>,
        depth: usize,
    ) {
        let start = node.span.start..node.span.start + 1;
        for name in schema
            .get("required")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
        {
            if !members.iter().any(|member| member.key == name) {
                problems.push(DataProblem::warning(
                    start.clone(),
                    format!("Falta a propriedade obrigatória \"{name}\"."),
                ));
            }
        }
        let closed = schema.get("additionalProperties") == Some(&Json::Bool(false));
        for member in members {
            let children = self.children(schema, &Segment::Key(member.key.clone()));
            if children.is_empty() && closed {
                problems.push(DataProblem::warning(
                    member.key_span.clone(),
                    format!("A propriedade \"{}\" não é permitida aqui.", member.key),
                ));
            }
            for child in children {
                self.check(child, &member.value, problems, depth + 1);
            }
        }
    }

    fn check_limits(&self, schema: &Json, node: &Node, problems: &mut Vec<DataProblem>) {
        let number = |key: &str| schema.get(key).and_then(Json::as_f64);
        let mut warn =
            |message: String| problems.push(DataProblem::warning(node.span.clone(), message));
        match &node.value {
            Value::Number(value) => {
                if let Some(minimum) = number("minimum").filter(|minimum| value < minimum) {
                    warn(format!("O valor mínimo é {minimum}."));
                }
                if let Some(maximum) = number("maximum").filter(|maximum| value > maximum) {
                    warn(format!("O valor máximo é {maximum}."));
                }
            }
            Value::String(text) => {
                let length = text.chars().count() as f64;
                if let Some(minimum) = number("minLength").filter(|minimum| length < *minimum) {
                    warn(format!("O texto precisa de pelo menos {minimum} caracteres."));
                }
                if let Some(maximum) = number("maxLength").filter(|maximum| length > *maximum) {
                    warn(format!("O texto pode ter no máximo {maximum} caracteres."));
                }
                if let Some(pattern) = schema.get("pattern").and_then(Json::as_str)
                    && self.matches_pattern(pattern, text) == Some(false)
                {
                    warn("O texto não segue o formato esperado.".to_owned());
                }
            }
            Value::Array(items) => {
                if let Some(minimum) =
                    number("minItems").filter(|minimum| (items.len() as f64) < *minimum)
                {
                    warn(format!("A lista precisa de pelo menos {minimum} itens."));
                }
            }
            _ => {}
        }
    }
}

fn percent_decode(text: &str) -> String {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && let Some(byte) =
                text.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(byte);
            at += 3;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn types_of(schema: &Json) -> Vec<&str> {
    match schema.get("type") {
        Some(Json::String(name)) => vec![name.as_str()],
        Some(Json::Array(names)) => names.iter().filter_map(Json::as_str).collect(),
        _ => Vec::new(),
    }
}

fn type_name(name: &str) -> &str {
    match name {
        "string" => "texto",
        "number" => "número",
        "integer" => "número inteiro",
        "boolean" => "true ou false",
        "object" => "objeto",
        "array" => "lista",
        "null" => "null",
        other => other,
    }
}

fn type_label(schema: &Json) -> Option<String> {
    let types = types_of(schema);
    (!types.is_empty())
        .then(|| types.iter().map(|name| type_name(name)).collect::<Vec<_>>().join(" | "))
}

fn description(schema: &Json) -> Option<String> {
    ["description", "markdownDescription"]
        .iter()
        .find_map(|key| schema.get(*key).and_then(Json::as_str))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::language::data::json::parse;

    fn schema() -> Schema {
        Schema::new(json!({
            "type": "object",
            "properties": {
                "Logging": { "$ref": "#/definitions/logging" },
                "AllowedHosts": { "type": "string", "description": "Hosts aceitos." },
                "Port": { "type": "integer", "minimum": 1 }
            },
            "required": ["AllowedHosts"],
            "definitions": {
                "logging": {
                    "type": "object",
                    "properties": { "LogLevel": { "$ref": "#/definitions/levels" } }
                },
                "levels": {
                    "type": "object",
                    "additionalProperties": { "$ref": "#/definitions/level" }
                },
                "level": {
                    "enum": ["Trace", "Debug", "Information", "Warning", "Error", "Critical", "None"]
                },
                "closed": { "type": "object", "additionalProperties": false }
            }
        }))
    }

    #[test]
    fn completes_keys_and_values_through_references() {
        let schema = schema();
        let names: Vec<_> = schema
            .properties(&[], &["Port".into()], true)
            .into_iter()
            .map(|item| item.insert)
            .collect();
        assert_eq!(names, ["\"Logging\": ", "\"AllowedHosts\": "]);
        let path = [Segment::Key("Logging".into())];
        assert_eq!(schema.properties(&path, &[], false)[0].label, "LogLevel");
        let path = [
            Segment::Key("Logging".into()),
            Segment::Key("LogLevel".into()),
            Segment::Key("Default".into()),
        ];
        let values: Vec<_> =
            schema.values(&path, true).into_iter().map(|item| item.insert).collect();
        assert_eq!(values[0], "\"Trace\"");
        assert_eq!(values.len(), 7);
        assert_eq!(
            schema.description(&[Segment::Key("AllowedHosts".into())]).as_deref(),
            Some("Hosts aceitos.")
        );
    }

    #[test]
    fn checks_types_enums_and_required() {
        let text =
            r#"{ "Port": 0, "Logging": { "LogLevel": { "Default": "Verbose" } }, "Outro": 1 }"#;
        let (root, _) = parse(text, false);
        let problems = schema().validate(&root.unwrap());
        let found: Vec<_> = problems
            .iter()
            .map(|problem| (&text[problem.range.clone()], problem.message.as_str()))
            .collect();
        assert_eq!(found[0], ("{", "Falta a propriedade obrigatória \"AllowedHosts\"."));
        assert_eq!(found[1], ("0", "O valor mínimo é 1."));
        assert_eq!(found[2].0, "\"Verbose\"");
        assert!(found[2].1.starts_with("Valor não permitido. Valores aceitos: \"Trace\""));
        assert_eq!(found.len(), 3, "propriedades extras são aceitas: {found:?}");
        let (root, _) = parse(r#"{ "AllowedHosts": 3 }"#, false);
        assert_eq!(
            schema().validate(&root.unwrap())[0].message,
            "Tipo errado: era esperado texto."
        );
    }

    #[test]
    fn any_of_passes_when_one_branch_does() {
        let schema = Schema::new(json!({
            "properties": { "v": { "anyOf": [ { "type": "string" }, { "type": "object", "required": ["x"] } ] } }
        }));
        let (ok, _) = parse(r#"{ "v": "a" }"#, false);
        assert!(schema.validate(&ok.unwrap()).is_empty());
        let (bad, _) = parse(r#"{ "v": {} }"#, false);
        assert_eq!(
            schema.validate(&bad.unwrap())[0].message,
            "Falta a propriedade obrigatória \"x\"."
        );
        let closed =
            Schema::new(json!({ "additionalProperties": false, "properties": { "a": {} } }));
        let (extra, _) = parse(r#"{ "a": 1, "b": 2 }"#, false);
        assert_eq!(
            closed.validate(&extra.unwrap())[0].message,
            "A propriedade \"b\" não é permitida aqui."
        );
    }
}
