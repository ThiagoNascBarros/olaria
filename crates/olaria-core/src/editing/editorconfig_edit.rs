//! Changes an `.editorconfig` one key at a time (OLARIA-044): comments, order, blank lines and
//! line endings stay as they are, so the file of a team changes only in the line that matters.

use std::ops::Range;

/// The section new C# keys go to.
const CSHARP: &str = "*.cs";

/// The value a key has for C# files in this file alone. The last section that has it wins, as in
/// any `.editorconfig`.
pub fn get<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let line = lines(text).filter(|line| line.csharp && line.is(key)).last()?;
    Some(&text[line.value])
}

/// Writes the value of a key for C# files, or takes the key away with `None`.
pub fn set(text: &str, key: &str, value: Option<&str>) -> String {
    let mut result = text.to_owned();
    let found = lines(text).filter(|line| line.csharp && line.is(key)).last();
    match (found, value) {
        (Some(line), Some(value)) => result.replace_range(line.value, value),
        (Some(line), None) => result.replace_range(line.range, ""),
        (None, Some(value)) => insert(&mut result, key, value),
        (None, None) => {}
    }
    result
}

/// Every key that starts with `prefix` for C# files, in the order of the file.
pub fn keys<'a>(text: &'a str, prefix: &str) -> Vec<(&'a str, &'a str)> {
    let starts =
        |key: &str| key.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix));
    lines(text)
        .filter(|line| line.csharp && starts(line.key))
        .map(|line| (line.key, &text[line.value]))
        .collect()
}

/// `true:warning` as the value and the severity that comes after it.
pub fn split_severity(value: &str) -> (&str, Option<&str>) {
    match value.rsplit_once(':') {
        Some((value, severity)) => (value.trim(), Some(severity.trim())),
        None => (value.trim(), None),
    }
}

/// The start of a new `.editorconfig`: only what .NET does without one, to change from there.
pub fn new_file() -> String {
    "# Regras de estilo deste repositório: https://editorconfig.org\n\
     root = true\n\n\
     [*]\nindent_style = space\n\n\
     [*.cs]\nindent_size = 4\n"
        .to_owned()
}

/// A `key = value` line.
struct Line<'a> {
    key: &'a str,
    value: Range<usize>,
    /// With its line break.
    range: Range<usize>,
    /// Whether its section is about C# files.
    csharp: bool,
}

impl Line<'_> {
    fn is(&self, key: &str) -> bool {
        self.key.eq_ignore_ascii_case(key)
    }
}

fn lines(text: &str) -> impl Iterator<Item = Line<'_>> {
    let mut at = 0;
    let mut csharp = false;
    text.split_inclusive('\n').filter_map(move |full| {
        let start = at;
        at += full.len();
        let body = full.trim();
        if let Some(name) = header(body) {
            csharp = is_csharp(name);
            return None;
        }
        if body.starts_with(['#', ';']) {
            return None;
        }
        let (key, value) = full.split_once('=')?;
        // A comment after the value needs a space before the mark.
        let end = [" #", " ;", "\t#", "\t;"].iter().filter_map(|mark| value.find(mark)).min();
        let shown = value[..end.unwrap_or(value.len())].trim();
        let blank = value.len() - value.trim_start().len();
        let from = start + key.len() + 1 + if shown.is_empty() { 0 } else { blank };
        let range = start..start + full.len();
        Some(Line { key: key.trim(), value: from..from + shown.len(), range, csharp })
    })
}

fn header(line: &str) -> Option<&str> {
    line.strip_prefix('[')?.strip_suffix(']')
}

/// Whether a section applies to every C# file: `*`, `*.cs`, `*.{cs,vb}` or `**.cs`.
fn is_csharp(section: &str) -> bool {
    let name = section.trim_start_matches('/');
    let name = name.strip_prefix("**/").unwrap_or(name);
    let Some(rest) = name.strip_prefix('*') else {
        // `{*.cs,*.vb}`
        let inside = name.strip_prefix('{').and_then(|it| it.strip_suffix('}'));
        return inside.is_some_and(|inside| inside.split(',').any(|it| is_csharp(it.trim())));
    };
    let rest = rest.trim_start_matches('*');
    match rest.strip_prefix('.') {
        None => rest.is_empty(),
        Some(extensions) => {
            let list = extensions.strip_prefix('{').and_then(|it| it.strip_suffix('}'));
            list.unwrap_or(extensions).split(',').any(|it| it.trim().eq_ignore_ascii_case("cs"))
        }
    }
}

fn insert(text: &mut String, key: &str, value: &str) {
    let line_break = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let entry = format!("{key} = {value}");
    match end_of_section(text) {
        // The last line may have no line break of its own.
        Some(at) if !text[..at].ends_with('\n') => {
            text.insert_str(at, &format!("{line_break}{entry}"));
        }
        Some(at) => text.insert_str(at, &format!("{entry}{line_break}")),
        None => {
            if !text.is_empty() {
                let missing = if text.ends_with('\n') { "" } else { line_break };
                text.push_str(&format!("{missing}{line_break}"));
            }
            text.push_str(&format!("[{CSHARP}]{line_break}{entry}{line_break}"));
        }
    }
}

/// After the last line that is not blank of the last C# section. A section for every file does
/// not count: C# keys there would work, but nobody looks for them there.
fn end_of_section(text: &str) -> Option<usize> {
    let mut at = 0;
    let mut inside = false;
    let mut end = None;
    for line in text.split_inclusive('\n') {
        at += line.len();
        let body = line.trim();
        if let Some(name) = header(body) {
            inside = is_csharp(name) && name.contains("cs");
        }
        if inside && !body.is_empty() {
            end = Some(at);
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape of the one of dotnet/runtime.
    const TEAM: &str = "# editorconfig.org\nroot = true\n\n[*]\nindent_size = 4 # todos\n\n\
        # C# files\n[*.cs]\n# New line preferences\ncsharp_new_line_before_open_brace = all\n\
        csharp_style_var_for_built_in_types = false:suggestion\n\n# Other\n\n\
        [*.{csproj,props}]\nindent_size = 2\n\n[*.sh]\nend_of_line = lf\n";

    #[test]
    fn a_new_value_changes_only_its_line() {
        let key = "csharp_style_var_for_built_in_types";
        assert_eq!(get(TEAM, key), Some("false:suggestion"));
        let changed = set(TEAM, key, Some("true:warning"));
        assert_eq!(changed, TEAM.replace("false:suggestion", "true:warning"));
        assert_eq!(set(&changed, key, Some("false:suggestion")), TEAM);
        // Not the value of the other sections, and the comment stays.
        assert_eq!(get(TEAM, "INDENT_SIZE"), Some("4"));
        assert!(set(TEAM, "indent_size", Some("8")).contains("indent_size = 8 # todos\n"));
        assert_eq!(get(TEAM, "end_of_line"), None);
    }

    #[test]
    fn a_new_key_goes_to_the_end_of_the_csharp_section() {
        let changed = set(TEAM, "csharp_prefer_braces", Some("true"));
        assert_eq!(
            changed,
            TEAM.replace("# Other\n\n", "# Other\ncsharp_prefer_braces = true\n\n")
        );
        assert_eq!(set(&changed, "csharp_prefer_braces", None), TEAM);
        assert_eq!(set(TEAM, "csharp_prefer_braces", None), TEAM);
    }

    #[test]
    fn makes_the_section_when_there_is_none() {
        assert_eq!(set("", "a", Some("1")), "[*.cs]\na = 1\n");
        assert_eq!(set("[*]\r\nx = 1", "a", Some("2")), "[*]\r\nx = 1\r\n\r\n[*.cs]\r\na = 2\r\n");
        assert_eq!(set("[*.cs]\nx = 1", "a", Some("2")), "[*.cs]\nx = 1\na = 2");
        assert_eq!(set("[*.cs]\na =\n", "a", Some("2")), "[*.cs]\na =2\n");
    }

    #[test]
    fn the_last_section_with_the_key_wins() {
        let text = "[*]\na = 1\n[*.{cs,vb}]\na = 2\n[*.vb]\na = 3\n[src/*.cs]\na = 4\n";
        assert_eq!(get(text, "a"), Some("2"));
        assert_eq!(set(text, "a", Some("9")), text.replace("= 2", "= 9"));
    }

    #[test]
    fn knows_the_sections_of_csharp_files() {
        for name in ["*", "*.cs", "*.{cs,vb}", "*.{csx, cs}", "**.cs", "**/*.cs", "{*.cs,*.vb}"] {
            assert!(is_csharp(name), "{name}");
        }
        for name in ["*.vb", "*.csproj", "Program.cs", "src/**.cs", "*.g.cs", "{a,b}", "Makefile"] {
            assert!(!is_csharp(name), "{name}");
        }
    }

    #[test]
    fn lists_the_severities_of_the_rules() {
        let text = "[*.cs]\ndotnet_diagnostic.CA1822.severity = warning\nx = 1\n\
            dotnet_diagnostic.IDE0005.severity=error\n[*.vb]\ndotnet_diagnostic.A.severity = none\n";
        assert_eq!(
            keys(text, "dotnet_diagnostic."),
            [
                ("dotnet_diagnostic.CA1822.severity", "warning"),
                ("dotnet_diagnostic.IDE0005.severity", "error")
            ]
        );
    }

    #[test]
    fn the_severity_comes_after_the_value() {
        assert_eq!(split_severity("true:warning"), ("true", Some("warning")));
        assert_eq!(split_severity("all"), ("all", None));
        assert_eq!(split_severity("true : none"), ("true", Some("none")));
    }

    #[test]
    fn a_new_file_already_has_the_csharp_section() {
        let text = new_file();
        assert_eq!(get(&text, "indent_size"), Some("4"));
        assert!(set(&text, "a", Some("1")).ends_with("indent_size = 4\na = 1\n"));
    }
}
