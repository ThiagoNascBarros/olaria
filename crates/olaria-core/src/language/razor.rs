//! Razor pages and components. Roslyn 5.13 reads them by itself ("cohosting"): it keeps the C# and
//! hands the HTML of the page back to the editor, with the C# hidden, in `razor/updateHtml`. The
//! questions about that HTML come back too, and [`super::html`] answers them.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use super::{csharp::uri_to_path, html};

/// The language id the server expects for these files.
pub const LANGUAGE_ID: &str = "aspnetcorerazor";

pub fn is_razor(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("razor") || extension.eq_ignore_ascii_case("cshtml")
    })
}

/// The HTML of the open pages, as the server sees it.
#[derive(Debug, Default)]
pub struct HtmlDocuments {
    /// The version of the text (`checksum`) and the text.
    pages: HashMap<PathBuf, (String, String)>,
}

impl HtmlDocuments {
    /// Answers a request of the server about HTML. `None` when it is about something else.
    pub fn answer(&mut self, method: &str, params: &Value) -> Option<Value> {
        let path = || uri_to_path(params["textDocument"]["uri"].as_str()?);
        if method == "razor/updateHtml" {
            let text = params["text"].as_str().unwrap_or_default().to_owned();
            let checksum = params["checksum"].as_str().unwrap_or_default().to_owned();
            self.pages.insert(path()?, (checksum, text));
            return Some(Value::Null);
        }
        // Everything else about HTML carries the original request inside.
        let request = params.get("request")?;
        let page = path().and_then(|path| self.pages.get(&path));
        // The user already typed something else.
        let page = page.filter(|(checksum, _)| params["checksum"] == checksum.as_str());
        Some(match (method, page) {
            ("textDocument/completion", page) => {
                // Without a list, the server would leave the components out as well.
                let items = page
                    .map(|(_, text)| html::complete(text, offset_of(text, &request["position"])));
                let items: Vec<Value> = items.unwrap_or_default().iter().map(item).collect();
                json!({"isIncomplete": false, "items": items})
            }
            // The server indents tags together with the C#, and only wants to know what else to do.
            ("textDocument/formatting" | "textDocument/rangeFormatting", _) => json!([]),
            _ => Value::Null,
        })
    }

    pub fn close(&mut self, path: &Path) {
        self.pages.remove(path);
    }
}

fn item(suggestion: &html::Suggestion) -> Value {
    json!({
        "label": suggestion.label,
        "kind": match suggestion.kind {
            html::Kind::Element => 10,
            html::Kind::Attribute => 5,
            html::Kind::Value => 12,
        },
        "insertText": suggestion.insert,
        "insertTextFormat": if suggestion.insert.contains("$0") { 2 } else { 1 },
    })
}

/// A position of the protocol, in UTF-16 units, as a byte offset.
fn offset_of(text: &str, position: &Value) -> usize {
    let number = |key: &str| position[key].as_u64().unwrap_or(0) as usize;
    let (line, character) = (number("line"), number("character"));
    let start = match line {
        0 => 0,
        line => match text.match_indices('\n').nth(line - 1) {
            Some((at, _)) => at + 1,
            None => return text.len(),
        },
    };
    let mut units = 0;
    for (at, c) in text[start..].char_indices() {
        if units >= character || c == '\n' {
            return start + at;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// Start of the name that ends at `offset`. Tags and attributes have `-`, `:` and `@` in the name,
/// such as `asp-for` and `@bind:event`, where in C# they would be operators.
pub fn name_start(text: &str, offset: usize) -> Option<usize> {
    html::is_name_place(text, offset).then(|| {
        let is_name = |c: &char| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '@' | '.');
        let length = text[..offset].chars().rev().take_while(is_name).map(char::len_utf8);
        offset - length.sum::<usize>()
    })
}

/// Whether the end of `before` is inside a `@code { }` or `@functions { }` block.
fn in_code_block(before: &str) -> bool {
    let start = ["@code", "@functions"].iter().filter_map(|name| before.rfind(name)).max();
    let Some(start) = start else { return false };
    let block = &before[start..];
    let count = |wanted: char| block.chars().filter(|c| *c == wanted).count();
    count('{') > count('}')
}

/// After typing `>`: the element just opened, whose `</name>` goes after the cursor.
pub fn tag_to_close(before: &str, after: &str) -> Option<String> {
    if in_code_block(before) { None } else { html::tag_to_close(before, after) }
}

/// After typing `</`: the element to close.
pub fn element_to_close(before: &str) -> Option<String> {
    if in_code_block(before) { None } else { html::element_to_close(before) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "file:///a/Pagina.razor";

    fn update(documents: &mut HtmlDocuments, checksum: &str, text: &str) {
        let answer = documents.answer(
            "razor/updateHtml",
            &json!({"textDocument": {"uri": PAGE}, "checksum": checksum, "text": text}),
        );
        assert_eq!(answer, Some(Value::Null));
    }

    /// As Roslyn 5.13 sends it.
    fn complete(documents: &mut HtmlDocuments, checksum: &str, line: u32, character: u32) -> Value {
        let request = json!({
            "textDocument": {"uri": PAGE},
            "checksum": checksum,
            "request": {
                "context": {"triggerKind": 1},
                "textDocument": {"uri": PAGE},
                "position": {"line": line, "character": character},
            },
        });
        documents.answer("textDocument/completion", &request).unwrap()
    }

    fn labels(answer: &Value) -> Vec<&str> {
        let items = answer["items"].as_array().unwrap();
        items.iter().map(|item| item["label"].as_str().unwrap()).collect()
    }

    #[test]
    fn only_pages_and_components() {
        assert!(is_razor(Path::new("/a/Home.razor")) && is_razor(Path::new("Index.cshtml")));
        assert!(!is_razor(Path::new("Home.razor.cs")) && !is_razor(Path::new("Home.razor.css")));
    }

    #[test]
    fn html_questions_are_about_the_text_the_server_sent() {
        let mut documents = HtmlDocuments::default();
        update(&mut documents, "a", "/*~*/ /*~~*/\n<p>ação</p><di");
        assert!(labels(&complete(&mut documents, "a", 1, 14)).contains(&"div"));
        // The list is empty, and not missing, when the text already changed.
        assert_eq!(
            complete(&mut documents, "b", 1, 14),
            json!({"isIncomplete": false, "items": []})
        );
        documents.close(Path::new("/a/Pagina.razor"));
        assert!(labels(&complete(&mut documents, "a", 1, 14)).is_empty());
    }

    #[test]
    fn attributes_leave_the_cursor_inside_the_quotes() {
        let mut documents = HtmlDocuments::default();
        update(&mut documents, "a", "<a  ></a>");
        let answer = complete(&mut documents, "a", 0, 3);
        let items = answer["items"].as_array().unwrap();
        let href = items.iter().find(|item| item["label"] == "href").unwrap();
        assert_eq!(
            (&href["insertText"], &href["insertTextFormat"]),
            (&json!("href=\"$0\""), &json!(2))
        );
    }

    #[test]
    fn the_server_formats_and_the_rest_has_no_answer() {
        let mut documents = HtmlDocuments::default();
        let params = json!({"textDocument": {"uri": PAGE}, "checksum": "a", "request": {}});
        assert_eq!(documents.answer("textDocument/formatting", &params), Some(json!([])));
        assert_eq!(documents.answer("textDocument/hover", &params), Some(Value::Null));
        assert_eq!(documents.answer("workspace/configuration", &json!({"items": []})), None);
    }

    #[test]
    fn names_in_tags_have_hyphens_and_in_code_they_do_not() {
        let start = |text: &str| name_start(text, text.len()).map(|at| text[at..].to_owned());
        assert_eq!(start("<input asp-fo").as_deref(), Some("asp-fo"));
        assert_eq!(start("<input @bind:ev").as_deref(), Some("@bind:ev"));
        assert_eq!(start("<Cont").as_deref(), Some("Cont"));
        assert_eq!(start("<p>@(a-b"), None);
        assert_eq!(start("<li @onclick=\"() => a-b"), None);
        assert_eq!(start("@code { var x = new List<int>(a-b"), None);
    }

    #[test]
    fn generic_types_do_not_get_a_closing_tag() {
        assert_eq!(tag_to_close("<div>", "").as_deref(), Some("div"));
        assert_eq!(tag_to_close("<Grid T=\"List<int>\">", "").as_deref(), Some("Grid"));
        assert_eq!(tag_to_close("@{ var a = new List<int>", ""), None);
        assert_eq!(tag_to_close("@code {\n    string A = \"<b>", ""), None);
        assert_eq!(tag_to_close("@code { int A; }\n<b>", "").as_deref(), Some("b"));
        assert_eq!(element_to_close("<ul><li>a<br></").as_deref(), Some("li"));
    }
}
