//! Edits as text replacements on the original file: what is not touched stays byte for byte
//! (comments, order, blank lines, tabs and `\r\n`).

use std::ops::Range;

use roxmltree::Node;

use super::{CsprojError, Found, Scope, combine, elements, parse_condition, parse_project};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CsprojEdit {
    /// An empty value removes the property.
    SetProperty {
        name: String,
        scope: Scope,
        value: String,
    },
    RemoveProperty {
        name: String,
        scope: Scope,
    },
    /// Metadata is written as attributes, as Visual Studio does for `Using` and packages.
    SetItem {
        kind: String,
        include: String,
        metadata: Vec<(String, String)>,
    },
    RemoveItem {
        kind: String,
        include: String,
    },
    /// `PreBuild` or `PostBuild`; no command (or an empty one) removes the target.
    SetTarget {
        name: String,
        exec: Option<String>,
    },
}

impl CsprojEdit {
    pub fn set(name: &str, scope: Scope, value: &str) -> Self {
        CsprojEdit::SetProperty { name: name.to_owned(), scope, value: value.to_owned() }
    }
}

/// Applies the edits in order, each on the text the previous one left.
pub fn apply(text: &str, edits: &[CsprojEdit]) -> Result<String, CsprojError> {
    let mut text = text.to_owned();
    for edit in edits {
        text = match edit {
            CsprojEdit::SetProperty { name, scope, value } if value.is_empty() => {
                remove_property(&text, name, scope)?
            }
            CsprojEdit::SetProperty { name, scope, value } => {
                set_property(&text, name, scope, value)?
            }
            CsprojEdit::RemoveProperty { name, scope } => remove_property(&text, name, scope)?,
            CsprojEdit::SetItem { kind, include, metadata } => {
                set_item(&text, kind, include, metadata)?
            }
            CsprojEdit::RemoveItem { kind, include } => remove_item(&text, kind, include)?,
            CsprojEdit::SetTarget { name, exec } => set_target(&text, name, exec.as_deref())?,
        };
    }
    Ok(text)
}

struct Layout {
    newline: &'static str,
    unit: String,
}

fn layout(text: &str, root: Node) -> Layout {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let root_indent = indent_before(text, root.range().start);
    let nested = elements(root).find_map(|group| {
        let child = elements(group).next()?;
        let outer = indent_before(text, group.range().start);
        let inner = indent_before(text, child.range().start);
        inner.strip_prefix(outer).filter(|unit| !unit.is_empty()).map(str::to_owned)
    });
    let top = elements(root).next().and_then(|first| {
        let indent = indent_before(text, first.range().start);
        indent.strip_prefix(root_indent).filter(|unit| !unit.is_empty()).map(str::to_owned)
    });
    Layout { newline, unit: nested.or(top).unwrap_or_else(|| "  ".to_owned()) }
}

/// The spaces and tabs between the start of the line and `at`, if only those come before it.
fn indent_before(text: &str, at: usize) -> &str {
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let indent = &text[line..at];
    if indent.chars().all(|c| c == ' ' || c == '\t') { indent } else { "" }
}

/// Byte after the `>` that ends the start tag at `start`, skipping quoted attribute values.
fn tag_end(text: &str, start: usize) -> usize {
    let mut quote = None;
    for (i, c) in text[start..].char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return start + i + 1,
            _ => {}
        }
    }
    text.len()
}

/// The element plus the line break and indentation before it, so no blank line is left.
fn removal(text: &str, range: Range<usize>) -> Range<usize> {
    let bytes = text.as_bytes();
    let mut start = range.start;
    while start > 0 && matches!(bytes[start - 1], b' ' | b'\t') {
        start -= 1;
    }
    if start > 0 && bytes[start - 1] == b'\n' {
        start -= 1;
        if start > 0 && bytes[start - 1] == b'\r' {
            start -= 1;
        }
    } else {
        return range;
    }
    // Between two blank lines (a group among groups): take one of them too.
    let blank_before = text[..start].ends_with('\n');
    let after = text[range.end..].trim_start_matches([' ', '\t', '\r']);
    let blank_after = after
        .strip_prefix('\n')
        .is_some_and(|rest| rest.trim_start_matches([' ', '\t', '\r']).starts_with('\n'));
    if blank_before && blank_after {
        start -= 1;
        if start > 0 && bytes[start - 1] == b'\r' {
            start -= 1;
        }
    }
    start..range.end
}

fn replace(text: &str, range: Range<usize>, with: &str) -> String {
    format!("{}{with}{}", &text[..range.start], &text[range.end..])
}

fn escape_text(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn escape_attribute(value: &str) -> String {
    escape_text(value).replace('"', "&quot;").replace('\r', "&#xD;").replace('\n', "&#xA;")
}

fn property_element<'a, 'input>(
    root: Node<'a, 'input>,
    name: &str,
    scope: &Scope,
) -> Option<Node<'a, 'input>> {
    let groups = elements(root).filter(|g| g.tag_name().name() == "PropertyGroup");
    groups
        .flat_map(|group| {
            let condition = group.attribute("Condition");
            elements(group).filter(move |element| {
                element.tag_name().name().eq_ignore_ascii_case(name)
                    && matches!(combine(condition, element.attribute("Condition")),
                        Found::Scope(found) if found.same(scope))
            })
        })
        .last()
}

fn set_property(text: &str, name: &str, scope: &Scope, value: &str) -> Result<String, CsprojError> {
    let document = parse_project(text)?;
    let root = document.root_element();
    if let Some(element) = property_element(root, name, scope) {
        return Ok(replace_value(text, element, &escape_text(value)));
    }
    let snippet = format!("<{name}>{}</{name}>", escape_text(value));
    let group = elements(root).find(|g| {
        g.tag_name().name() == "PropertyGroup"
            && matches!(parse_condition(g.attribute("Condition")), Found::Scope(s) if s.same(scope))
    });
    Ok(match group {
        Some(group) => insert_into_group(text, root, group, &snippet),
        None => {
            let condition = scope.condition().map(|c| condition_attribute(&c));
            new_group(text, root, "PropertyGroup", &condition.unwrap_or_default(), &snippet)
        }
    })
}

/// Swaps only the text between the tags, keeping the start tag as written.
fn replace_value(text: &str, element: Node, value: &str) -> String {
    let range = element.range();
    let open_end = tag_end(text, range.start);
    let name = element.tag_name().name();
    if text[..open_end].ends_with("/>") {
        let open = text[range.start..open_end - 2].trim_end();
        return replace(text, range, &format!("{open}>{value}</{name}>"));
    }
    let close = text[..range.end].rfind("</").unwrap_or(range.end);
    replace(text, open_end..close, value)
}

fn remove_property(text: &str, name: &str, scope: &Scope) -> Result<String, CsprojError> {
    let document = parse_project(text)?;
    let root = document.root_element();
    let Some(element) = property_element(root, name, scope) else { return Ok(text.to_owned()) };
    let Some(group) = element.parent() else { return Ok(text.to_owned()) };
    let alone = elements(group).count() == 1 && !group.children().any(|c| c.is_comment());
    let target = if alone && group.attribute("Condition").is_some() { group } else { element };
    Ok(replace(text, removal(text, target.range()), ""))
}

fn insert_into_group(text: &str, root: Node, group: Node, snippet: &str) -> String {
    let Layout { newline, unit } = layout(text, root);
    if let Some(last) = elements(group).last() {
        let indent = indent_before(text, last.range().start);
        let at = last.range().end;
        return replace(text, at..at, &format!("{newline}{indent}{snippet}"));
    }
    let outer = indent_before(text, group.range().start);
    let open_end = tag_end(text, group.range().start);
    let name = group.tag_name().name();
    let body = format!("{newline}{outer}{unit}{snippet}{newline}{outer}");
    if text[..open_end].ends_with("/>") {
        let open = text[group.range().start..open_end - 2].trim_end();
        return replace(text, group.range(), &format!("{open}>{body}</{name}>"));
    }
    let close = text[..group.range().end].rfind("</").unwrap_or(group.range().end);
    if text[open_end..close].trim().is_empty() {
        return replace(text, open_end..close, &body);
    }
    // Only comments inside: add after them.
    let indent = format!("{outer}{unit}");
    let before = text[..close].trim_end_matches([' ', '\t', '\r', '\n']).len();
    replace(text, before..before, &format!("{newline}{indent}{snippet}"))
}

/// Adds a group after the last one of the same kind (or of properties), with a blank line before.
fn new_group(text: &str, root: Node, tag: &str, attribute: &str, snippet: &str) -> String {
    let Layout { newline, unit } = layout(text, root);
    let same = |name: &str| elements(root).filter(|e| e.tag_name().name() == name).last();
    let anchor = match tag {
        "Target" => elements(root).last(),
        _ => same(tag).or_else(|| same("PropertyGroup")).or_else(|| elements(root).last()),
    };
    match anchor {
        Some(anchor) => {
            let indent = indent_before(text, anchor.range().start);
            let group = format!(
                "{newline}{newline}{indent}<{tag}{attribute}>{newline}{indent}{unit}{snippet}{newline}{indent}</{tag}>"
            );
            let at = anchor.range().end;
            replace(text, at..at, &group)
        }
        None => {
            let root_indent = indent_before(text, root.range().start).to_owned();
            let indent = format!("{root_indent}{unit}");
            let close = text[..root.range().end].rfind("</").unwrap_or(root.range().end);
            let before = text[..close].trim_end_matches([' ', '\t', '\r', '\n']).len();
            let group = format!(
                "{newline}{indent}<{tag}{attribute}>{newline}{indent}{unit}{snippet}{newline}{indent}</{tag}>{newline}{root_indent}"
            );
            replace(text, before..close, &group)
        }
    }
}

fn item_element<'a, 'input>(
    root: Node<'a, 'input>,
    kind: &str,
    include: &str,
) -> Option<Node<'a, 'input>> {
    elements(root)
        .filter(|g| g.tag_name().name() == "ItemGroup" && g.attribute("Condition").is_none())
        .flat_map(elements)
        .find(|e| {
            e.tag_name().name() == kind
                && e.attribute("Include").is_some_and(|i| i.eq_ignore_ascii_case(include))
        })
}

fn render_item(kind: &str, include: &str, metadata: &[(String, String)]) -> String {
    let mut item = format!("<{kind} Include=\"{}\"", escape_attribute(include));
    for (name, value) in metadata {
        item.push_str(&format!(" {name}=\"{}\"", escape_attribute(value)));
    }
    item.push_str(" />");
    item
}

fn set_item(
    text: &str,
    kind: &str,
    include: &str,
    metadata: &[(String, String)],
) -> Result<String, CsprojError> {
    let document = parse_project(text)?;
    let root = document.root_element();
    let rendered = render_item(kind, include, metadata);
    if let Some(element) = item_element(root, kind, include) {
        return Ok(replace(text, element.range(), &rendered));
    }
    let group = elements(root).find(|g| {
        g.tag_name().name() == "ItemGroup"
            && g.attribute("Condition").is_none()
            && elements(*g).any(|e| e.tag_name().name() == kind)
    });
    Ok(match group {
        Some(group) => insert_into_group(text, root, group, &rendered),
        None => new_group(text, root, "ItemGroup", "", &rendered),
    })
}

fn remove_item(text: &str, kind: &str, include: &str) -> Result<String, CsprojError> {
    let document = parse_project(text)?;
    let root = document.root_element();
    let Some(element) = item_element(root, kind, include) else { return Ok(text.to_owned()) };
    let Some(group) = element.parent() else { return Ok(text.to_owned()) };
    let alone = elements(group).count() == 1 && !group.children().any(|c| c.is_comment());
    let target = if alone { group } else { element };
    Ok(replace(text, removal(text, target.range()), ""))
}

fn set_target(text: &str, name: &str, exec: Option<&str>) -> Result<String, CsprojError> {
    let hook = match name {
        "PreBuild" => "BeforeTargets=\"PreBuildEvent\"",
        "PostBuild" => "AfterTargets=\"PostBuildEvent\"",
        other => return Err(CsprojError::Target(other.to_owned())),
    };
    let document = parse_project(text)?;
    let root = document.root_element();
    let existing = elements(root)
        .find(|e| e.tag_name().name() == "Target" && e.attribute("Name") == Some(name));
    let command = exec.filter(|c| !c.trim().is_empty());
    let Some(command) = command else {
        return Ok(match existing {
            Some(target) => replace(text, removal(text, target.range()), ""),
            None => text.to_owned(),
        });
    };
    let exec_tag = format!("<Exec Command=\"{}\" />", escape_attribute(command));
    if let Some(target) = existing {
        if let Some(old) = elements(target).find(|e| e.tag_name().name() == "Exec") {
            return Ok(replace(text, old.range(), &exec_tag));
        }
        return Ok(insert_into_group(text, root, target, &exec_tag));
    }
    let attributes = format!(" Name=\"{name}\" {hook}");
    Ok(new_group(text, root, "Target", &attributes, &exec_tag))
}

fn condition_attribute(condition: &str) -> String {
    format!(" Condition=\"{}\"", escape_attribute(condition))
}
