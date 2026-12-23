//! XML: whether it is well formed, closing tags as they are typed, where the cursor is for
//! completions and formatting by depth.

use super::{DataProblem, offset_of, word_at};

/// The error of a badly formed document, where it is.
pub fn check(text: &str) -> Option<DataProblem> {
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let error = roxmltree::Document::parse_with_options(text, options).err()?;
    let position = error.pos();
    let at = offset_of(
        text,
        position.row.saturating_sub(1) as usize,
        position.col.saturating_sub(1) as usize,
    );
    let end = text[at.min(text.len())..].chars().next().map_or(at, |c| at + c.len_utf8());
    Some(DataProblem::error(at..end, format!("XML mal formado: {error}.")))
}

/// The tags in `text`, as (start, end, kind, name), skipping comments, CDATA and declarations.
fn tags(text: &str) -> Vec<(usize, usize, TagKind, &str)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find('<').map(|found| at + found) {
        let rest = &text[start..];
        let (end, kind) = if rest.starts_with("<!--") {
            (rest.find("-->").map(|end| start + end + 3), None)
        } else if rest.starts_with("<![CDATA[") {
            (rest.find("]]>").map(|end| start + end + 3), None)
        } else if rest.starts_with("<?") || rest.starts_with("<!") {
            (rest.find('>').map(|end| start + end + 1), None)
        } else {
            let end = tag_end(rest).map(|end| start + end + 1);
            let kind = match (
                rest.starts_with("</"),
                end.is_some_and(|end| text[..end].ends_with("/>")),
            ) {
                (true, _) => TagKind::Close,
                (false, true) => TagKind::SelfClosing,
                (false, false) => TagKind::Open,
            };
            (end, Some(kind))
        };
        let Some(end) = end else { break };
        if let Some(kind) = kind {
            let name_start = start + if kind == TagKind::Close { 2 } else { 1 };
            let name_end = text[name_start..end]
                .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
                .map_or(end, |found| name_start + found);
            found.push((start, end, kind, &text[name_start..name_end]));
        }
        at = end;
    }
    found
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagKind {
    Open,
    Close,
    SelfClosing,
}

/// Where the `>` of the tag starting `rest` is, skipping quoted attribute values.
fn tag_end(rest: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in rest.char_indices().skip(1) {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(at),
            (None, '<') => return None,
            _ => {}
        }
    }
    None
}

/// Whether `text` is one tag, from its `<` to its `>`.
pub fn is_whole_tag(text: &str) -> bool {
    tag_end(text).is_some_and(|end| end + 1 == text.len())
}

/// The elements open at the end of `before`, from the root.
pub fn open_elements(before: &str) -> Vec<String> {
    let mut stack: Vec<String> = Vec::new();
    for (_, _, kind, name) in tags(before) {
        match kind {
            TagKind::Open => stack.push(name.to_owned()),
            TagKind::Close => {
                if let Some(ix) = stack.iter().rposition(|open| open == name) {
                    stack.truncate(ix);
                }
            }
            TagKind::SelfClosing => {}
        }
    }
    stack
}

/// After typing `>`: the name of the tag just opened, whose `</name>` goes after the cursor.
/// `None` when it was not an opening tag or the tag is already closed right after.
pub fn tag_to_close(before: &str, after: &str) -> Option<String> {
    opened_by(&before[before.rfind('<')?..], after)
}

/// The same, for a whole `tag`.
pub fn opened_by(tag: &str, after: &str) -> Option<String> {
    if !tag.ends_with('>')
        || tag.ends_with("/>")
        || tag.starts_with("</")
        || tag.starts_with("<!")
        || tag.starts_with("<?")
    {
        return None;
    }
    if tag_end(tag)? != tag.len() - 1 {
        return None;
    }
    let name: String =
        tag[1..].chars().take_while(|c| !c.is_whitespace() && *c != '>' && *c != '/').collect();
    if name.is_empty() || after.trim_start().starts_with(&format!("</{name}>")) {
        return None;
    }
    Some(name)
}

/// After typing `</`: the name of the element to close.
pub fn element_to_close(before: &str) -> Option<String> {
    let before = before.strip_suffix("</")?;
    open_elements(before).pop()
}

/// What the cursor is on, for completions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmlPlace {
    /// After `<`: an element inside `parent`.
    Element { parent: Option<String> },
    /// Inside a tag, after its name: an attribute of `element`.
    Attribute { element: String, existing: Vec<String> },
    /// Inside the quotes of `attribute`.
    AttributeValue { element: String, attribute: String },
    /// The text of `element`, as `<TargetFramework>net|`.
    Text { element: String, parent: Option<String> },
}

/// Where the cursor at `offset` is, and the range a chosen item replaces.
pub fn place_at(text: &str, offset: usize) -> Option<(XmlPlace, std::ops::Range<usize>)> {
    let before = &text[..offset];
    let replace = word_at(text, offset);
    let last_open = before.rfind('<');
    let last_close = before.rfind('>');
    let in_tag = match (last_open, last_close) {
        (Some(open), Some(close)) => open > close,
        (Some(_), None) => true,
        _ => false,
    };
    if in_tag {
        let start = last_open?;
        let tag = &before[start + 1..];
        if tag.starts_with('/') || tag.starts_with('!') || tag.starts_with('?') {
            return None;
        }
        let mut stack = open_elements(&before[..start]);
        let name: String = tag.chars().take_while(|c| !c.is_whitespace()).collect();
        if name.len() == tag.len() {
            return Some((XmlPlace::Element { parent: stack.pop() }, replace));
        }
        // An odd number of quotes: inside an attribute value.
        let quotes = tag.matches('"').count();
        if quotes % 2 == 1 {
            let opening = tag.rfind('"')?;
            let attribute = tag[..opening].trim_end().strip_suffix('=')?.trim_end();
            let attribute = attribute.rsplit(char::is_whitespace).next()?.to_owned();
            let value_start = start + 1 + opening + 1;
            let value_end = text[offset..].find('"').map_or(offset, |end| offset + end);
            return Some((
                XmlPlace::AttributeValue { element: name, attribute },
                value_start..value_end,
            ));
        }
        let existing = tag
            .split('"')
            .step_by(2)
            .filter_map(|part| part.trim_end().strip_suffix('='))
            .filter_map(|part| part.split_whitespace().last())
            .map(str::to_owned)
            .collect();
        return Some((XmlPlace::Attribute { element: name, existing }, replace));
    }
    let mut stack = open_elements(before);
    let element = stack.pop()?;
    Some((XmlPlace::Text { element, parent: stack.pop() }, replace))
}

/// The document with each element on its own line, indented by depth. Elements with only
/// text stay on one line; text, comments and attributes are kept as they are. `None` when
/// the document is badly formed.
pub fn format(text: &str, indent: &str) -> Option<String> {
    if check(text).is_some() {
        return None;
    }
    let mut out = String::new();
    let mut depth = 0usize;
    let mut at = 0;
    let line = |out: &mut String, depth: usize| {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&indent.repeat(depth));
    };
    while at < text.len() {
        let rest = &text[at..];
        let Some(start) = rest.find('<') else {
            let tail = rest.trim();
            if !tail.is_empty() {
                line(&mut out, depth);
                out.push_str(tail);
            }
            break;
        };
        let between = rest[..start].trim();
        if !between.is_empty() {
            line(&mut out, depth);
            out.push_str(between);
        }
        let tag_start = at + start;
        let tag = &text[tag_start..];
        let end = if tag.starts_with("<!--") {
            tag.find("-->").map(|end| end + 3)
        } else if tag.starts_with("<![CDATA[") {
            tag.find("]]>").map(|end| end + 3)
        } else {
            tag_end(tag).map(|end| end + 1)
        }?;
        let source = &tag[..end];
        let is_close = source.starts_with("</");
        let is_open = !is_close
            && !source.starts_with("<!")
            && !source.starts_with("<?")
            && !source.ends_with("/>");
        if is_close {
            depth = depth.saturating_sub(1);
        }
        // `<a>text</a>` stays on one line.
        let after = &text[tag_start + end..];
        if is_open
            && let Some(next) = after.find('<')
            && after[next..].starts_with("</")
            && !after[..next].contains('\n')
            && !after[..next].trim().is_empty()
            && let Some(close_end) = after[next..].find('>')
        {
            line(&mut out, depth);
            out.push_str(source);
            out.push_str(&after[..next]);
            out.push_str(&after[next..next + close_end + 1]);
            at = tag_start + end + next + close_end + 1;
            continue;
        }
        line(&mut out, depth);
        out.push_str(source);
        if is_open {
            depth += 1;
        }
        at = tag_start + end;
    }
    out.push('\n');
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badly_formed_shows_where() {
        let text = "<Project>\n  <PropertyGroup>\n  </Project>\n";
        let problem = check(text).unwrap();
        assert!(problem.message.starts_with("XML mal formado"), "{}", problem.message);
        assert_eq!(&text[problem.range.start..problem.range.start + 3], "</P");
        assert_eq!(check("<a><b/></a>"), None);
    }

    #[test]
    fn closes_tags_as_typed() {
        assert_eq!(tag_to_close("<Project><PropertyGroup>", "").as_deref(), Some("PropertyGroup"));
        assert_eq!(tag_to_close("<a x=\"1>2\">", "").as_deref(), Some("a"));
        assert_eq!(tag_to_close("<a/>", ""), None);
        assert_eq!(tag_to_close("</a>", ""), None);
        assert_eq!(tag_to_close("<a>", "</a>"), None);
        assert_eq!(
            element_to_close("<Project>\n  <ItemGroup>\n  </").as_deref(),
            Some("ItemGroup")
        );
        assert_eq!(open_elements("<a><b></b><c/><!-- <d> -->"), ["a"]);
    }

    #[test]
    fn places_for_completion() {
        let text = "<Project>\n  <PropertyGroup>\n    <Tar";
        let (place, range) = place_at(text, text.len()).unwrap();
        assert_eq!(place, XmlPlace::Element { parent: Some("PropertyGroup".into()) });
        assert_eq!(&text[range], "Tar");
        let text = "<ItemGroup><PackageReference Include=\"Serilog\" Ver";
        let (place, _) = place_at(text, text.len()).unwrap();
        assert_eq!(
            place,
            XmlPlace::Attribute {
                element: "PackageReference".into(),
                existing: vec!["Include".into()]
            }
        );
        let text = "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><OutputType>Ex";
        let (place, range) = place_at(text, text.len()).unwrap();
        assert_eq!(
            place,
            XmlPlace::Text { element: "OutputType".into(), parent: Some("PropertyGroup".into()) }
        );
        assert_eq!(&text[range], "Ex");
        let text = "<Project Sdk=\"Micro\">";
        let (place, range) = place_at(text, 18).unwrap();
        assert_eq!(
            place,
            XmlPlace::AttributeValue { element: "Project".into(), attribute: "Sdk".into() }
        );
        assert_eq!(&text[range], "Micro");
    }

    #[test]
    fn formats_by_depth_keeping_comments() {
        let text = "<Project Sdk=\"Microsoft.NET.Sdk\"><!-- app --><PropertyGroup><OutputType>Exe</OutputType>\n<Nullable>enable</Nullable></PropertyGroup><ItemGroup><None Include=\"a.txt\" /></ItemGroup></Project>";
        let formatted = format(text, "  ").unwrap();
        assert_eq!(
            formatted,
            "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <!-- app -->\n  <PropertyGroup>\n    <OutputType>Exe</OutputType>\n    <Nullable>enable</Nullable>\n  </PropertyGroup>\n  <ItemGroup>\n    <None Include=\"a.txt\" />\n  </ItemGroup>\n</Project>\n"
        );
        assert_eq!(format(&formatted, "  ").unwrap(), formatted);
        assert_eq!(format("<a>", "  "), None);
    }
}
