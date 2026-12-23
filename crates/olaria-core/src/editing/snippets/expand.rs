//! Turns a snippet into the text to insert, with where its fields and its end are.

use std::ops::Range;

use super::{Piece, Snippet, SnippetFn};

/// Where the snippet goes in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// The spaces at the start of the line of the cursor: every new line of the snippet gets them.
    pub indent: String,
    /// One level of indentation, from the `.editorconfig`: four spaces or a tab.
    pub indent_unit: String,
    /// `\n` or `\r\n`, as the file uses.
    pub line_ending: String,
    /// The text of `$selected$`, for "Envolver com".
    pub selected: Option<String>,
    /// The class around the cursor, for `ClassName()`.
    pub class_name: Option<String>,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            indent: String::new(),
            indent_unit: "    ".into(),
            line_ending: "\n".into(),
            selected: None,
            class_name: None,
        }
    }
}

/// A field in the inserted text: every copy of it, in byte offsets of [`Expansion::text`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandedField {
    pub id: String,
    pub tooltip: String,
    pub ranges: Vec<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expansion {
    pub text: String,
    /// The fields `Tab` goes through, in the order they are declared.
    pub fields: Vec<ExpandedField>,
    /// Where the cursor ends: `$end$`, or the end of the text.
    pub end: usize,
}

pub fn expand(snippet: &Snippet, context: &Context) -> Expansion {
    let mut text = String::new();
    let mut ranges: Vec<(String, Range<usize>)> = Vec::new();
    let mut end = None;
    for piece in &snippet.body {
        match piece {
            Piece::Text(code) => push_code(&mut text, code, context),
            Piece::Field(id) => {
                let Some(field) = snippet.fields.iter().find(|field| &field.id == id) else {
                    continue;
                };
                let value = match &field.function {
                    Some(SnippetFn::ClassName) => {
                        context.class_name.clone().unwrap_or_else(|| field.default.clone())
                    }
                    Some(SnippetFn::SimpleTypeName(name)) => simple_type_name(name),
                    _ => field.default.clone(),
                };
                let start = text.len();
                text.push_str(&value);
                if field.editable {
                    ranges.push((id.clone(), start..text.len()));
                }
            }
            Piece::End => end = Some(text.len()),
            Piece::Selected => {
                if let Some(selected) = &context.selected {
                    push_selected(&mut text, selected, context);
                }
            }
        }
    }
    let fields = snippet
        .fields
        .iter()
        .filter_map(|field| {
            let found: Vec<Range<usize>> = ranges
                .iter()
                .filter(|(id, _)| *id == field.id)
                .map(|(_, range)| range.clone())
                .collect();
            (!found.is_empty()).then(|| ExpandedField {
                id: field.id.clone(),
                tooltip: field.tooltip.clone(),
                ranges: found,
            })
        })
        .collect();
    let end = end.unwrap_or(text.len());
    Expansion { text, fields, end }
}

/// Code of the snippet: each new line gets the indentation of the cursor's line, and the tabs at
/// the start of a line of the snippet become the file's indentation.
fn push_code(text: &mut String, code: &str, context: &Context) {
    for (index, line) in code.split('\n').enumerate() {
        if index > 0 {
            text.push_str(&context.line_ending);
            text.push_str(&context.indent);
            let tabs = line.len() - line.trim_start_matches('\t').len();
            for _ in 0..tabs {
                text.push_str(&context.indent_unit);
            }
            text.push_str(&line[tabs..]);
        } else {
            text.push_str(line);
        }
    }
}

/// The selection, without its own indentation, at the indentation of where `$selected$` is.
fn push_selected(text: &mut String, selected: &str, context: &Context) {
    let selected = selected.replace("\r\n", "\n");
    let selected = selected.strip_suffix('\n').unwrap_or(&selected);
    let lines: Vec<&str> = selected.split('\n').collect();
    let common = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let line_start = text.rfind('\n').map_or(0, |at| at + 1);
    let here: String = text[line_start..].chars().take_while(|c| c.is_whitespace()).collect();
    for (index, line) in lines.iter().enumerate() {
        let line = line.get(common..).unwrap_or_else(|| line.trim_start());
        if index > 0 {
            text.push_str(&context.line_ending);
            if !line.is_empty() {
                text.push_str(&here);
            }
        }
        text.push_str(line);
    }
}

/// `global::System.Exception` → `Exception`.
fn simple_type_name(name: &str) -> String {
    let name = name.trim().trim_start_matches("global::");
    name.rsplit('.').next().unwrap_or(name).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editing::snippets::{SnippetSource, parse};

    fn snippet(declarations: &str, code: &str) -> Snippet {
        let text = format!(
            "<CodeSnippets><CodeSnippet><Header><Title>t</Title></Header><Snippet>\
             <Declarations>{declarations}</Declarations>\
             <Code Language=\"csharp\"><![CDATA[{code}]]></Code></Snippet></CodeSnippet></CodeSnippets>"
        );
        parse(&text, SnippetSource::Builtin).unwrap().remove(0)
    }

    #[test]
    fn prop_has_two_fields_and_an_end() {
        let prop = snippet(
            "<Literal><ID>type</ID><Default>int</Default></Literal>\
             <Literal><ID>property</ID><Default>MyProperty</Default></Literal>",
            "public $type$ $property$ { get; set; }$end$",
        );
        let expansion = expand(&prop, &Context::default());
        assert_eq!(expansion.text, "public int MyProperty { get; set; }");
        assert_eq!(expansion.fields[0].ranges, std::slice::from_ref(&(7..10)));
        assert_eq!(expansion.fields[1].ranges, std::slice::from_ref(&(11..21)));
        assert_eq!(expansion.end, 35);
    }

    #[test]
    fn linked_copies_indentation_and_crlf() {
        let for_loop = snippet(
            "<Literal><ID>index</ID><Default>i</Default></Literal>\
             <Literal><ID>max</ID><Default>length</Default></Literal>",
            "for (int $index$ = 0; $index$ < $max$; $index$++)\n{\n\t$selected$ $end$\n}",
        );
        let context =
            Context { indent: "        ".into(), line_ending: "\r\n".into(), ..Context::default() };
        let expansion = expand(&for_loop, &context);
        assert_eq!(
            expansion.text,
            "for (int i = 0; i < length; i++)\r\n        {\r\n             \r\n        }"
        );
        assert_eq!(expansion.fields[0].ranges, [9..10, 16..17, 28..29]);
        assert_eq!(&expansion.text[expansion.end..expansion.end + 2], "\r\n");
    }

    #[test]
    fn selected_text_is_indented_inside_the_block() {
        let try_block = snippet(
            "<Literal><ID>expression</ID><Default>Exception</Default></Literal>",
            "try\n{\n\t$selected$\n}\ncatch ($expression$)\n{\n\t$end$\n}",
        );
        let context = Context {
            indent: "    ".into(),
            selected: Some("        Salvar();\n        if (ok)\n            Enviar();\n".into()),
            ..Context::default()
        };
        let text = expand(&try_block, &context).text;
        assert_eq!(
            text,
            "try\n    {\n        Salvar();\n        if (ok)\n            Enviar();\n    }\n    \
             catch (Exception)\n    {\n        \n    }"
        );
    }

    #[test]
    fn functions_fill_their_fields() {
        let ctor = snippet(
            "<Literal Editable=\"false\"><ID>classname</ID><Function>ClassName()</Function>\
             <Default>ClassNamePlaceholder</Default></Literal>\
             <Literal Editable=\"false\"><ID>type</ID>\
             <Function>SimpleTypeName(global::System.Exception)</Function></Literal>",
            "public $classname$() { } // $type$",
        );
        let context = Context { class_name: Some("Pedido".into()), ..Context::default() };
        let expansion = expand(&ctor, &context);
        assert_eq!(expansion.text, "public Pedido() { } // Exception");
        assert!(expansion.fields.is_empty());
        assert_eq!(
            expand(&ctor, &Context::default()).text,
            "public ClassNamePlaceholder() { } // Exception"
        );
    }
}
