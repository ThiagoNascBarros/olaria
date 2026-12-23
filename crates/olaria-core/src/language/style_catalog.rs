//! The preferences of the `.editorconfig` designer (OLARIA-044), as in Visual Studio: the name of
//! each one, what it can be, how the code looks with it and what .NET does without it.

use std::{fs, path::Path, sync::LazyLock};

use serde::Deserialize;

use crate::editing::editorconfig_edit::{get, keys, set, split_severity};

/// The tab of the designer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
pub enum Page {
    Whitespace,
    CodeStyle,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
    /// Code written this way. Empty when there is nothing to see.
    pub example: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preference {
    pub page: Page,
    pub group: String,
    pub key: String,
    pub title: String,
    /// The rule that reports what does not follow it. Empty for what only the formatter reads.
    pub rule: String,
    /// What applies when no file says anything. Empty when it depends on the file.
    pub default: String,
    pub choices: Vec<Choice>,
}

/// How much a rule shows up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    None,
    /// Only in the quick actions.
    Silent,
    Suggestion,
    Warning,
    Error,
}

impl Severity {
    pub const ALL: [Self; 5] =
        [Self::Silent, Self::Suggestion, Self::Warning, Self::Error, Self::None];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Nenhum",
            Self::Silent => "Somente refatoração",
            Self::Suggestion => "Sugestão",
            Self::Warning => "Aviso",
            Self::Error => "Erro",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Silent => "silent",
            Self::Suggestion => "suggestion",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }

    fn read(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "refactoring" => Some(Self::Silent),
            text => Self::ALL.into_iter().find(|it| it.key() == text),
        }
    }
}

/// What a file says about a preference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    /// Also when it is none of the choices, as it may be right for a newer version.
    pub value: String,
    pub severity: Option<Severity>,
    /// Whether the file says it, or it is what .NET does by itself.
    pub written: bool,
}

impl Preference {
    pub fn read(&self, text: &str) -> Setting {
        let default = |value: &str, written| Setting {
            value: value.to_owned(),
            severity: (!self.rule.is_empty()).then_some(Severity::Silent),
            written,
        };
        let Some(written) = get(text, &self.key) else { return default(&self.default, false) };
        let (value, severity) = split_severity(written);
        let severity = severity.and_then(Severity::read);
        let rule = || severity_of(text, &self.rule);
        let mut setting = default(value, true);
        if let Some(severity) = severity.or_else(rule) {
            setting.severity = Some(severity);
        }
        setting
    }

    /// Another value. The severity stays as it was written.
    pub fn value_change(&self, text: &str, value: &str) -> Change {
        let severity = get(text, &self.key).and_then(|it| split_severity(it).1);
        let value = match severity {
            Some(severity) => format!("{value}:{severity}"),
            None => value.to_owned(),
        };
        Change { key: self.key.clone(), value: Some(value) }
    }

    /// Another severity, next to the value, where Visual Studio writes it.
    pub fn severity_change(&self, text: &str, severity: Severity) -> Change {
        let value = format!("{}:{}", self.read(text).value, severity.key());
        Change { key: self.key.clone(), value: Some(value) }
    }

    pub fn choice(&self, value: &str) -> Option<&Choice> {
        self.choices.iter().find(|choice| choice.value.eq_ignore_ascii_case(value))
    }
}

/// `dotnet_diagnostic.<rule>.severity`.
pub fn severity_of(text: &str, rule: &str) -> Option<Severity> {
    get(text, &severity_key(rule)).and_then(Severity::read)
}

/// `None` leaves the rule as .NET has it.
pub fn rule_change(rule: &str, severity: Option<Severity>) -> Change {
    Change { key: severity_key(rule), value: severity.map(|it| it.key().to_owned()) }
}

/// One key of the file written, or taken away with `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub key: String,
    pub value: Option<String>,
}

impl Change {
    pub fn apply(&self, text: &str) -> String {
        set(text, &self.key, self.value.as_deref())
    }

    /// What takes it back, given the file before it.
    pub fn undo(&self, before: &str) -> Self {
        Self { key: self.key.clone(), value: get(before, &self.key).map(str::to_owned) }
    }
}

fn severity_key(rule: &str) -> String {
    format!("dotnet_diagnostic.{rule}.severity")
}

/// A rule of the "Analisadores" tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    /// In English, as the SDK writes it. Empty for a rule only the file mentions.
    pub title: String,
}

/// The rules in a `.globalconfig` of the SDK, which has a line `# CA1000: Title` before each.
pub fn rules(global_config: &str) -> Vec<Rule> {
    let entry = |line: &str| {
        let (id, title) = line.strip_prefix("# ")?.split_once(": ")?;
        let is_id = id.starts_with(|c: char| c.is_ascii_uppercase())
            && id.ends_with(|c: char| c.is_ascii_digit())
            && id.chars().all(|c| c.is_ascii_alphanumeric());
        is_id.then(|| Rule { id: id.to_owned(), title: title.trim().to_owned() })
    };
    global_config.lines().filter_map(entry).collect()
}

/// The rules that come with the newest SDK in `dotnet_root`: those of the language and those of .NET.
pub fn sdk_rules(dotnet_root: &Path) -> Vec<Rule> {
    let version = |name: &str| -> Option<Vec<u32>> {
        name.split(['.', '-']).take(3).map(|part| part.parse().ok()).collect()
    };
    let folders = fs::read_dir(dotnet_root.join("sdk")).into_iter().flatten().flatten();
    let newest = folders
        .filter_map(|it| Some((version(&it.file_name().to_string_lossy())?, it.path())))
        .max();
    let Some((version, folder)) = newest else { return Vec::new() };
    let sdk = folder.join("Sdks/Microsoft.NET.Sdk");
    let major = version.first().copied().unwrap_or_default();
    let files = [
        sdk.join("codestyle/cs/build/config/analysislevelstyle_all.globalconfig"),
        sdk.join(format!("analyzers/build/config/analysislevel_{major}_all.globalconfig")),
    ];
    files
        .iter()
        .filter_map(|file| fs::read_to_string(file).ok())
        .flat_map(|it| rules(&it))
        .collect()
}

/// The rules of the SDK and, first, those the file mentions that it does not have.
pub fn rules_for(text: &str, sdk: &[Rule]) -> Vec<Rule> {
    let mentioned = keys(text, "dotnet_diagnostic.").into_iter().filter_map(|(key, _)| {
        let id = key.get("dotnet_diagnostic.".len()..)?.strip_suffix(".severity")?;
        let known = sdk.iter().any(|rule| rule.id.eq_ignore_ascii_case(id));
        (!known).then(|| Rule { id: id.to_owned(), title: String::new() })
    });
    mentioned.chain(sdk.iter().cloned()).collect()
}

/// A naming convention, which the designer only shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamingRule {
    pub name: String,
    pub symbols: String,
    pub style: String,
    pub severity: Option<Severity>,
}

pub fn naming_rules(text: &str) -> Vec<NamingRule> {
    const PREFIX: &str = "dotnet_naming_rule.";
    let mut rules: Vec<NamingRule> = Vec::new();
    for (key, value) in keys(text, PREFIX) {
        let Some((name, field)) = key[PREFIX.len()..].split_once('.') else { continue };
        let index = rules.iter().position(|rule| rule.name == name).unwrap_or_else(|| {
            let (symbols, style) = Default::default();
            rules.push(NamingRule { name: name.to_owned(), symbols, style, severity: None });
            rules.len() - 1
        });
        match field {
            "symbols" => rules[index].symbols = value.to_owned(),
            "style" => rules[index].style = value.to_owned(),
            "severity" => rules[index].severity = Severity::read(value),
            _ => {}
        }
    }
    rules
}

/// The preferences of a group, as the catalog file has them.
#[derive(Deserialize)]
struct Group {
    page: Page,
    group: String,
    preferences: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    key: String,
    title: String,
    rule: String,
    default: String,
    choices: Vec<Choice>,
}

/// Every preference, in the order of the screen.
pub static CATALOG: LazyLock<Vec<Preference>> = LazyLock::new(|| {
    let text = include_str!("../../assets/style-catalog.json");
    // The tests make sure that it can be read.
    let groups: Vec<Group> = serde_json::from_str(text).unwrap_or_default();
    let preferences = |Group { page, group, preferences }: Group| {
        preferences.into_iter().map(move |entry| {
            let Entry { key, title, rule, default, choices } = entry;
            Preference { page, group: group.clone(), key, title, rule, default, choices }
        })
    };
    groups.into_iter().flat_map(preferences).collect()
});

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn find(key: &str) -> &'static Preference {
        CATALOG.iter().find(|it| it.key == key).unwrap()
    }

    #[test]
    fn every_preference_is_complete() {
        let keys: HashSet<_> = CATALOG.iter().map(|it| it.key.as_str()).collect();
        assert_eq!((keys.len(), CATALOG.len()), (70, 70));
        for preference in CATALOG.iter() {
            let key = &preference.key;
            assert!(preference.choices.len() > 1, "{key}");
            assert!(
                preference.default.is_empty() || preference.choice(&preference.default).is_some(),
                "{key}"
            );
            assert_eq!(preference.page == Page::Whitespace, preference.rule.is_empty(), "{key}");
        }
    }

    #[test]
    fn reads_the_value_and_where_it_comes_from() {
        let var = find("csharp_style_var_for_built_in_types");
        let default = var.read("[*.cs]\n");
        assert_eq!((default.value.as_str(), default.written), ("false", false));
        assert_eq!(default.severity, Some(Severity::Silent));
        let read = var.read("[*.cs]\ncsharp_style_var_for_built_in_types = true:warning\n");
        assert_eq!((read.value.as_str(), read.written), ("true", true));
        assert_eq!(read.severity, Some(Severity::Warning));
        // The newer way, by the rule.
        let text = "[*.cs]\ncsharp_style_var_for_built_in_types = true\n\
            dotnet_diagnostic.IDE0007.severity = error\n";
        assert_eq!(var.read(text).severity, Some(Severity::Error));
        assert_eq!(find("indent_size").read("[*]\nindent_size = 3\n").value, "3");
        assert_eq!(find("indent_size").read("").severity, None);
    }

    #[test]
    fn value_and_severity_change_apart() {
        let var = find("csharp_style_var_elsewhere");
        let text = var.severity_change("[*.cs]\n", Severity::Suggestion).apply("[*.cs]\n");
        assert_eq!(text, "[*.cs]\ncsharp_style_var_elsewhere = false:suggestion\n");
        let change = var.value_change(&text, "true");
        let changed = change.apply(&text);
        assert_eq!(changed, "[*.cs]\ncsharp_style_var_elsewhere = true:suggestion\n");
        assert_eq!(change.undo(&text).apply(&changed), text);
        let change = var.value_change("[*.cs]\n", "true");
        assert_eq!(change.value.as_deref(), Some("true"));
        assert_eq!(change.undo("[*.cs]\n").apply(&change.apply("[*.cs]\n")), "[*.cs]\n");
    }

    #[test]
    fn lists_the_rules_of_the_sdk_and_of_the_file() {
        let sdk = "# NOTE: Requires **VS2019 16.7** or later\n\n# Rules from '10.0' release\n\
            # CA1000: Do not declare static members on generic types\n\
            dotnet_diagnostic.CA1000.severity = warning\n\n# CA1822: Mark members as static\n";
        let sdk = rules(sdk);
        assert_eq!(sdk.iter().map(|it| it.id.as_str()).collect::<Vec<_>>(), ["CA1000", "CA1822"]);
        assert_eq!(sdk[1].title, "Mark members as static");
        let text = "[*.cs]\ndotnet_diagnostic.ca1822.severity = none\n\
            dotnet_diagnostic.SA1200.severity = warning\n";
        let all = rules_for(text, &sdk);
        assert_eq!(
            all.iter().map(|it| it.id.as_str()).collect::<Vec<_>>(),
            ["SA1200", "CA1000", "CA1822"]
        );
        assert_eq!(severity_of(text, "CA1822"), Some(Severity::None));
        assert_eq!(severity_of(text, "CA1000"), None);
        let changed = rule_change("CA1000", Some(Severity::Error)).apply(text);
        assert_eq!(severity_of(&changed, "CA1000"), Some(Severity::Error));
        assert_eq!(rule_change("CA1000", None).apply(&changed), text);
    }

    #[test]
    fn finds_the_rules_of_the_newest_sdk() {
        let root = tempfile::tempdir().unwrap();
        let write = |version: &str, file: &str, text: &str| {
            let file =
                root.path().join("sdk").join(version).join("Sdks/Microsoft.NET.Sdk").join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        write("9.0.300", "analyzers/build/config/analysislevel_9_all.globalconfig", "# CA1: Old\n");
        let config = "analyzers/build/config/analysislevel_10_all.globalconfig";
        write("10.0.116", config, "# CA2: New\n");
        let style = "codestyle/cs/build/config/analysislevelstyle_all.globalconfig";
        write("10.0.116", style, "# IDE0005: Using\n");
        let ids: Vec<_> = sdk_rules(root.path()).into_iter().map(|it| it.id).collect();
        assert_eq!(ids, ["IDE0005", "CA2"]);
        assert!(sdk_rules(Path::new("/nao/existe")).is_empty());
    }

    #[test]
    fn puts_the_naming_rules_together() {
        let text = "[*.cs]\ndotnet_naming_rule.interfaces.severity = warning\n\
            dotnet_naming_rule.interfaces.symbols = interface\n\
            dotnet_naming_rule.interfaces.style = begins_with_i\n\
            dotnet_naming_style.begins_with_i.required_prefix = I\n";
        let rule = NamingRule {
            name: "interfaces".into(),
            symbols: "interface".into(),
            style: "begins_with_i".into(),
            severity: Some(Severity::Warning),
        };
        assert_eq!(naming_rules(text), [rule]);
    }
}
