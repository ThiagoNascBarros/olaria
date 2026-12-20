//! The `Condition` forms that Visual Studio writes for per-configuration values.

use std::sync::LazyLock;

use regex::Regex;

/// Where a property applies.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    /// No `Condition`.
    All,
    /// `'$(Configuration)|$(Platform)'=='Release|AnyCPU'`, or without the platform.
    Config { configuration: String, platform: Option<String> },
}

impl Scope {
    pub fn config(configuration: &str, platform: Option<&str>) -> Self {
        Scope::Config {
            configuration: configuration.to_owned(),
            platform: platform.map(str::to_owned),
        }
    }

    /// The `Condition` text, as Visual Studio writes it; `None` for [`Scope::All`].
    pub fn condition(&self) -> Option<String> {
        match self {
            Scope::All => None,
            Scope::Config { configuration, platform: Some(platform) } => {
                Some(format!("'$(Configuration)|$(Platform)'=='{configuration}|{platform}'"))
            }
            Scope::Config { configuration, platform: None } => {
                Some(format!("'$(Configuration)'=='{configuration}'"))
            }
        }
    }

    /// MSBuild compares condition strings without case.
    pub fn same(&self, other: &Scope) -> bool {
        let eq = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        match (self, other) {
            (Scope::All, Scope::All) => true,
            (
                Scope::Config { configuration: c1, platform: p1 },
                Scope::Config { configuration: c2, platform: p2 },
            ) => {
                eq(c1, c2)
                    && match (p1, p2) {
                        (None, None) => true,
                        (Some(a), Some(b)) => eq(a, b),
                        _ => false,
                    }
            }
            _ => false,
        }
    }
}

/// A condition the project uses: one Olaria edits, or one it only shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Scope(Scope),
    /// Kept as written; the screen shows it read only.
    Unknown(String),
}

static WITH_PLATFORM: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\s*'\s*\$\(\s*Configuration\s*\)\s*\|\s*\$\(\s*Platform\s*\)\s*'\s*==\s*'([^'|]*)\|([^'|]*)'\s*$",
    )
    .ok()
});
static CONFIG_ONLY: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*'\s*\$\(\s*Configuration\s*\)\s*'\s*==\s*'([^'|]*)'\s*$").ok()
});

/// Reads a `Condition` attribute; `None` (no attribute) means [`Scope::All`].
pub fn parse_condition(condition: Option<&str>) -> Found {
    let Some(text) = condition else { return Found::Scope(Scope::All) };
    if text.trim().is_empty() {
        return Found::Scope(Scope::All);
    }
    if let Some(found) = WITH_PLATFORM.as_ref().and_then(|r| r.captures(text)) {
        return Found::Scope(Scope::config(found[1].trim(), Some(found[2].trim())));
    }
    if let Some(found) = CONFIG_ONLY.as_ref().and_then(|r| r.captures(text)) {
        return Found::Scope(Scope::config(found[1].trim(), None));
    }
    Found::Unknown(text.to_owned())
}

/// The scope of an element from its group's condition and its own.
pub fn combine(group: Option<&str>, element: Option<&str>) -> Found {
    match (parse_condition(group), parse_condition(element)) {
        (Found::Scope(Scope::All), own) => own,
        (outer, Found::Scope(Scope::All)) => outer,
        _ => Found::Unknown(format!(
            "{} and {}",
            group.unwrap_or_default(),
            element.unwrap_or_default()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_forms_visual_studio_writes() {
        let release = Scope::config("Release", Some("AnyCPU"));
        for text in [
            "'$(Configuration)|$(Platform)'=='Release|AnyCPU'",
            " '$(Configuration)|$(Platform)' == 'Release|AnyCPU' ",
            "'$(configuration)|$(platform)'=='Release|AnyCPU'",
        ] {
            assert_eq!(parse_condition(Some(text)), Found::Scope(release.clone()), "{text}");
        }
        assert_eq!(
            parse_condition(Some("'$(Configuration)' == 'Debug'")),
            Found::Scope(Scope::config("Debug", None))
        );
        assert_eq!(parse_condition(None), Found::Scope(Scope::All));
        let odd = "'$(TargetFramework)'=='net10.0'";
        assert_eq!(parse_condition(Some(odd)), Found::Unknown(odd.to_owned()));
    }

    #[test]
    fn writes_what_it_reads() {
        for scope in [Scope::config("Debug", Some("x64")), Scope::config("Release", None)] {
            let text = scope.condition().unwrap();
            assert_eq!(parse_condition(Some(&text)), Found::Scope(scope));
        }
        assert_eq!(Scope::All.condition(), None);
    }

    #[test]
    fn compares_without_case_and_combines_group_and_element() {
        assert!(
            Scope::config("release", Some("anycpu"))
                .same(&Scope::config("Release", Some("AnyCPU")))
        );
        assert!(!Scope::config("Release", None).same(&Scope::config("Release", Some("AnyCPU"))));
        let group = "'$(Configuration)'=='Debug'";
        assert_eq!(combine(Some(group), None), Found::Scope(Scope::config("Debug", None)));
        assert_eq!(combine(None, Some(group)), Found::Scope(Scope::config("Debug", None)));
        assert!(matches!(combine(Some(group), Some(group)), Found::Unknown(_)));
    }
}
