//! HTML inside Razor pages: which tags, attributes and values exist, from the HTML standard, and
//! closing tags as they are typed. There is no HTML server behind it.

use super::data::xml::{self, XmlPlace};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Element,
    Attribute,
    Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub label: String,
    /// `$0` is where the cursor goes.
    pub insert: String,
    pub kind: Kind,
}

/// Elements without content, which are never closed.
const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

const ELEMENTS: &[&str] = &[
    "a",
    "abbr",
    "address",
    "article",
    "aside",
    "audio",
    "b",
    "bdi",
    "bdo",
    "blockquote",
    "body",
    "button",
    "canvas",
    "caption",
    "cite",
    "code",
    "colgroup",
    "data",
    "datalist",
    "dd",
    "del",
    "details",
    "dfn",
    "dialog",
    "div",
    "dl",
    "dt",
    "em",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "html",
    "i",
    "iframe",
    "ins",
    "kbd",
    "label",
    "legend",
    "li",
    "main",
    "map",
    "mark",
    "menu",
    "meter",
    "nav",
    "noscript",
    "object",
    "ol",
    "optgroup",
    "option",
    "output",
    "p",
    "picture",
    "pre",
    "progress",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "script",
    "search",
    "section",
    "select",
    "slot",
    "small",
    "span",
    "strong",
    "style",
    "sub",
    "summary",
    "sup",
    "svg",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "time",
    "title",
    "tr",
    "u",
    "ul",
    "var",
    "video",
];

/// Attributes of every element.
const GLOBAL: &[&str] = &[
    "accesskey",
    "aria-describedby",
    "aria-expanded",
    "aria-hidden",
    "aria-label",
    "aria-labelledby",
    "aria-live",
    "autocapitalize",
    "autofocus",
    "class",
    "contenteditable",
    "dir",
    "draggable",
    "enterkeyhint",
    "hidden",
    "id",
    "inert",
    "inputmode",
    "lang",
    "popover",
    "role",
    "slot",
    "spellcheck",
    "style",
    "tabindex",
    "title",
    "translate",
];

/// Attributes that are on just by being there.
const BOOLEAN: &[&str] = &[
    "allowfullscreen",
    "async",
    "autofocus",
    "autoplay",
    "checked",
    "controls",
    "default",
    "defer",
    "disabled",
    "download",
    "formnovalidate",
    "hidden",
    "inert",
    "ismap",
    "loop",
    "multiple",
    "muted",
    "nomodule",
    "novalidate",
    "open",
    "playsinline",
    "readonly",
    "required",
    "reversed",
    "selected",
];

fn attributes_of(element: &str) -> &'static [&'static str] {
    match element {
        "a" => &["download", "href", "hreflang", "ping", "referrerpolicy", "rel", "target", "type"],
        "area" => &["alt", "coords", "download", "href", "rel", "shape", "target"],
        "audio" => &["autoplay", "controls", "crossorigin", "loop", "muted", "preload", "src"],
        "base" => &["href", "target"],
        "blockquote" | "q" => &["cite"],
        "button" => &[
            "disabled",
            "form",
            "formaction",
            "formenctype",
            "formmethod",
            "formnovalidate",
            "formtarget",
            "name",
            "popovertarget",
            "popovertargetaction",
            "type",
            "value",
        ],
        "canvas" => &["height", "width"],
        "col" | "colgroup" => &["span"],
        "data" | "meter" | "progress" | "li" => match element {
            "meter" => &["high", "low", "max", "min", "optimum", "value"],
            "progress" => &["max", "value"],
            _ => &["value"],
        },
        "del" | "ins" => &["cite", "datetime"],
        "details" => &["name", "open"],
        "dialog" => &["open"],
        "embed" => &["height", "src", "type", "width"],
        "fieldset" => &["disabled", "form", "name"],
        "form" => &[
            "accept-charset",
            "action",
            "autocomplete",
            "enctype",
            "method",
            "name",
            "novalidate",
            "rel",
            "target",
        ],
        "iframe" => &[
            "allow",
            "allowfullscreen",
            "height",
            "loading",
            "name",
            "referrerpolicy",
            "sandbox",
            "src",
            "srcdoc",
            "width",
        ],
        "img" => &[
            "alt",
            "crossorigin",
            "decoding",
            "fetchpriority",
            "height",
            "ismap",
            "loading",
            "referrerpolicy",
            "sizes",
            "src",
            "srcset",
            "usemap",
            "width",
        ],
        "input" => &[
            "accept",
            "alt",
            "autocomplete",
            "checked",
            "disabled",
            "form",
            "formaction",
            "formmethod",
            "formnovalidate",
            "height",
            "list",
            "max",
            "maxlength",
            "min",
            "minlength",
            "multiple",
            "name",
            "pattern",
            "placeholder",
            "readonly",
            "required",
            "size",
            "src",
            "step",
            "type",
            "value",
            "width",
        ],
        "label" | "output" => &["for", "form", "name"],
        "link" => &[
            "as",
            "crossorigin",
            "href",
            "hreflang",
            "integrity",
            "media",
            "referrerpolicy",
            "rel",
            "sizes",
            "type",
        ],
        "meta" => &["charset", "content", "http-equiv", "media", "name"],
        "object" => &["data", "form", "height", "name", "type", "width"],
        "ol" => &["reversed", "start", "type"],
        "optgroup" => &["disabled", "label"],
        "option" => &["disabled", "label", "selected", "value"],
        "script" => &[
            "async",
            "crossorigin",
            "defer",
            "integrity",
            "nomodule",
            "referrerpolicy",
            "src",
            "type",
        ],
        "select" => &["autocomplete", "disabled", "form", "multiple", "name", "required", "size"],
        "source" => &["height", "media", "sizes", "src", "srcset", "type", "width"],
        "style" => &["media"],
        "td" => &["colspan", "headers", "rowspan"],
        "textarea" => &[
            "autocomplete",
            "cols",
            "dirname",
            "disabled",
            "form",
            "maxlength",
            "minlength",
            "name",
            "placeholder",
            "readonly",
            "required",
            "rows",
            "wrap",
        ],
        "th" => &["abbr", "colspan", "headers", "rowspan", "scope"],
        "time" => &["datetime"],
        "track" => &["default", "kind", "label", "src", "srclang"],
        "video" => &[
            "autoplay",
            "controls",
            "crossorigin",
            "height",
            "loop",
            "muted",
            "playsinline",
            "poster",
            "preload",
            "src",
            "width",
        ],
        _ => &[],
    }
}

fn values_of(element: &str, attribute: &str) -> &'static [&'static str] {
    match (element, attribute) {
        ("input", "type") => &[
            "button",
            "checkbox",
            "color",
            "date",
            "datetime-local",
            "email",
            "file",
            "hidden",
            "image",
            "month",
            "number",
            "password",
            "radio",
            "range",
            "reset",
            "search",
            "submit",
            "tel",
            "text",
            "time",
            "url",
            "week",
        ],
        ("button", "type") => &["button", "reset", "submit"],
        ("script", "type") => &["importmap", "module", "text/javascript"],
        ("ol", "type") => &["1", "A", "I", "a", "i"],
        ("form", "method") | (_, "formmethod") => &["dialog", "get", "post"],
        ("form", "enctype") | (_, "formenctype") => {
            &["application/x-www-form-urlencoded", "multipart/form-data", "text/plain"]
        }
        ("form", "autocomplete") => &["off", "on"],
        ("a" | "area" | "base" | "form", "target") | (_, "formtarget") => {
            &["_blank", "_parent", "_self", "_top"]
        }
        ("link", "rel") => &[
            "alternate",
            "canonical",
            "icon",
            "manifest",
            "modulepreload",
            "preconnect",
            "preload",
            "stylesheet",
        ],
        ("a" | "area" | "form", "rel") => {
            &["external", "nofollow", "noopener", "noreferrer", "opener"]
        }
        ("img" | "iframe", "loading") => &["eager", "lazy"],
        ("img", "decoding") => &["async", "auto", "sync"],
        ("audio" | "video", "preload") => &["auto", "metadata", "none"],
        ("textarea", "wrap") => &["hard", "soft"],
        ("th", "scope") => &["col", "colgroup", "row", "rowgroup"],
        ("track", "kind") => &["captions", "chapters", "descriptions", "metadata", "subtitles"],
        (_, "crossorigin") => &["anonymous", "use-credentials"],
        (_, "dir") => &["auto", "ltr", "rtl"],
        (_, "aria-live") => &["assertive", "off", "polite"],
        (_, "aria-hidden" | "aria-expanded" | "draggable" | "spellcheck" | "contenteditable") => {
            &["false", "true"]
        }
        (_, "translate") => &["no", "yes"],
        (_, "inputmode") => {
            &["decimal", "email", "none", "numeric", "search", "tel", "text", "url"]
        }
        (_, "popover") => &["auto", "manual"],
        (_, "role") => &[
            "alert",
            "button",
            "dialog",
            "grid",
            "img",
            "link",
            "list",
            "listitem",
            "menu",
            "menuitem",
            "navigation",
            "presentation",
            "search",
            "status",
            "tab",
            "tablist",
            "tabpanel",
            "toolbar",
            "tooltip",
        ],
        _ => &[],
    }
}

/// What can go at `offset`: a tag after `<`, an attribute inside a tag or a value inside quotes.
pub fn complete(html: &str, offset: usize) -> Vec<Suggestion> {
    let suggest = |names: &mut dyn Iterator<Item = &&'static str>, kind| {
        let suggestion = |name: &&str| Suggestion {
            label: (*name).to_owned(),
            insert: match kind {
                Kind::Attribute if !BOOLEAN.contains(name) => format!("{name}=\"$0\""),
                _ => (*name).to_owned(),
            },
            kind,
        };
        names.map(suggestion).collect()
    };
    match place(html, offset) {
        Some(XmlPlace::Element { .. }) => suggest(&mut ELEMENTS.iter().chain(VOID), Kind::Element),
        // A component takes its own parameters, which the server knows.
        Some(XmlPlace::Attribute { element, .. })
            if element.starts_with(|c: char| c.is_uppercase()) =>
        {
            Vec::new()
        }
        Some(XmlPlace::Attribute { element, existing }) => {
            let names = attributes_of(&element).iter().chain(GLOBAL);
            suggest(
                &mut names.filter(|name| !existing.iter().any(|existing| existing == *name)),
                Kind::Attribute,
            )
        }
        Some(XmlPlace::AttributeValue { element, attribute }) => {
            suggest(&mut values_of(&element, &attribute).iter(), Kind::Value)
        }
        _ => Vec::new(),
    }
}

fn place(html: &str, offset: usize) -> Option<XmlPlace> {
    let html_until = html.get(..offset)?;
    let (place, _) = xml::place_at(html_until, offset)?;
    Some(place)
}

/// Whether the cursor is on the name of a tag or of an attribute.
pub(super) fn is_name_place(text: &str, offset: usize) -> bool {
    let before = &text[..offset];
    // `List<int`: a type, and not a tag.
    let is_type = before.rfind('<').is_some_and(|open| follows_name(before, open));
    !is_type
        && match place(text, offset) {
            Some(XmlPlace::Element { .. }) => true,
            Some(XmlPlace::Attribute { element, .. }) => !element.is_empty(),
            _ => false,
        }
}

fn follows_name(text: &str, at: usize) -> bool {
    text[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// After typing `>`: the element just opened. `None` for one without content, such as `<br>`.
pub fn tag_to_close(before: &str, after: &str) -> Option<String> {
    // The last `<` may be of a type inside an attribute.
    let mut opens = before.rmatch_indices('<').take(8).map(|(at, _)| at);
    let open = opens.find(|&at| xml::is_whole_tag(&before[at..]))?;
    if follows_name(before, open) {
        return None;
    }
    let name = xml::opened_by(&before[open..], after)?;
    let is_name = name.starts_with(|c: char| c.is_alphabetic());
    (is_name && !VOID.contains(&name.to_lowercase().as_str())).then_some(name)
}

/// After typing `</`: the innermost open element.
pub fn element_to_close(before: &str) -> Option<String> {
    let mut open = xml::open_elements(before.strip_suffix("</")?);
    open.retain(|name| {
        name.starts_with(|c: char| c.is_alphabetic())
            && !VOID.contains(&name.to_lowercase().as_str())
    });
    open.pop()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(html: &str) -> Vec<String> {
        complete(html, html.len()).into_iter().map(|item| item.label).collect()
    }

    fn has(html: &str, label: &str) -> bool {
        labels(html).iter().any(|item| item == label)
    }

    #[test]
    fn completes_tags_attributes_and_values() {
        assert!(has("<p><", "div") && has("<inp", "input"));
        assert!(has("<input ", "placeholder") && has("<input ", "class"));
        assert!(!has("<div ", "placeholder") && labels("<Contador ").is_empty());
        assert!(has("<input type=\"", "checkbox") && !has("<input type=\"", "class"));
        assert!(labels("texto ").is_empty());
        assert!(labels("<input name=\"").is_empty());
    }

    #[test]
    fn does_not_repeat_an_attribute() {
        assert!(!has("<input type=\"text\" ", "type"));
    }

    #[test]
    fn attributes_that_need_no_value_come_without_quotes() {
        let items = complete("<input ", 7);
        let insert = |label: &str| {
            items.iter().find(|item| item.label == label).map(|item| item.insert.as_str())
        };
        assert_eq!(insert("disabled"), Some("disabled"));
        assert_eq!(insert("type"), Some("type=\"$0\""));
    }

    #[test]
    fn no_repeated_names() {
        for names in [ELEMENTS, VOID, GLOBAL, BOOLEAN] {
            assert!(names.is_sorted());
        }
        let mut found = labels("<");
        let count = found.len();
        found.sort();
        found.dedup();
        assert_eq!(found.len(), count);
    }

    #[test]
    fn elements_without_content_are_not_closed() {
        assert_eq!(tag_to_close("<section class=\"a\">", "").as_deref(), Some("section"));
        assert_eq!(tag_to_close("<br>", ""), None);
        assert_eq!(tag_to_close("<p>", "</p>"), None);
        assert_eq!(tag_to_close("a > b >", ""), None);
        assert_eq!(element_to_close("<ul><li><img src=\"a\"></").as_deref(), Some("li"));
        assert_eq!(element_to_close("<p></p></"), None);
    }
}
