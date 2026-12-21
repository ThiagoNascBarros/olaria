//! The list of "Criar um novo projeto": project templates only, filters and search.

use std::{collections::HashMap, ops::Range};

use super::{Choice, Language, Platform, ProjectType, Template, TemplateKind};
use crate::editing::tree_filter::{fold, highlight};

/// The project templates, one per identity (the highest precedence wins), Microsoft first, then by
/// name, as Visual Studio shows them.
pub fn projects(all: Vec<Template>) -> Vec<Template> {
    let mut best: HashMap<String, Template> = HashMap::new();
    for template in all.into_iter().filter(|template| template.kind == TemplateKind::Project) {
        match best.get(&template.identity) {
            Some(kept) if kept.precedence >= template.precedence => {}
            _ => {
                best.insert(template.identity.clone(), template);
            }
        }
    }
    let mut list: Vec<Template> = best.into_values().collect();
    list.sort_by(|a, b| {
        b.is_microsoft()
            .cmp(&a.is_microsoft())
            .then_with(|| fold(&a.name).cmp(&fold(&b.name)))
            .then_with(|| a.language.cmp(&b.language))
    });
    list
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub language: Option<Language>,
    pub platform: Option<Platform>,
    pub project_type: Option<ProjectType>,
}

impl Query {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    /// Position in the list given to [`filter`].
    pub index: usize,
    /// Parts of the name and of the description to highlight, in bytes.
    pub name: Vec<Range<usize>>,
    pub description: Vec<Range<usize>>,
}

/// The templates that pass the three filters and contain every word of the search, in the name,
/// the short name, the description or the tags. Ignores case and accents. Name hits come first.
pub fn filter(templates: &[Template], query: &Query) -> Vec<Match> {
    let words: Vec<String> = query.text.split_whitespace().map(fold).collect();
    let mut found: Vec<(u8, Match)> = templates
        .iter()
        .enumerate()
        .filter(|(_, template)| {
            query.language.is_none_or(|language| template.language == language)
                && query.platform.is_none_or(|platform| template.platforms.contains(&platform))
                && query.project_type.is_none_or(|kind| template.project_type == kind)
        })
        .filter_map(|(index, template)| {
            let tags = template.classifications.join(" ");
            let all_words = words.iter().all(|word| {
                [&template.name, &template.short_name, &template.description, &tags]
                    .iter()
                    .any(|text| fold(text).contains(word.as_str()))
            });
            if !all_words {
                return None;
            }
            let part = |text: &str| {
                let mut ranges: Vec<Range<usize>> = words
                    .iter()
                    .filter_map(|word| highlight(text, std::slice::from_ref(word)))
                    .flatten()
                    .collect();
                ranges.sort_by_key(|range| range.start);
                ranges
            };
            let name = part(&template.name);
            let rank = if words.is_empty() || name.len() == words.len() { 0 } else { 1 };
            Some((rank, Match { index, name, description: part(&template.description) }))
        })
        .collect();
    // Stable: inside each rank, the order of the list stays.
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, found)| found).collect()
}

/// The values that each filter offers, taken from the list itself, in the order of the enums.
pub fn languages(templates: &[Template]) -> Vec<Language> {
    Language::ALL.into_iter().filter(|l| templates.iter().any(|t| t.language == *l)).collect()
}

pub fn platforms(templates: &[Template]) -> Vec<Platform> {
    Platform::ALL
        .into_iter()
        .filter(|p| templates.iter().any(|t| t.platforms.contains(p)))
        .collect()
}

pub fn project_types(templates: &[Template]) -> Vec<ProjectType> {
    ProjectType::ALL
        .into_iter()
        .filter(|k| templates.iter().any(|t| t.project_type == *k))
        .collect()
}

/// Frameworks that the installed SDK can build here: `netN.0` up to the SDK version, without the
/// Windows-only ones. If none is left, the list of the template stays as it is.
pub fn supported_frameworks(choices: &[Choice], sdk_major: u32) -> Vec<Choice> {
    let supported: Vec<Choice> = choices
        .iter()
        .filter(|choice| {
            let Some(version) = choice.value.strip_prefix("net") else { return false };
            let Some((major, minor)) = version.split_once('.') else { return false };
            major.parse::<u32>().is_ok_and(|major| (5..=sdk_major).contains(&major))
                && minor.chars().all(|c| c.is_ascii_digit())
        })
        .cloned()
        .collect();
    let mut list = if supported.is_empty() { choices.to_vec() } else { supported };
    for choice in &mut list {
        if let Some(name) = framework_name(&choice.value) {
            choice.label = name;
        }
    }
    list
}

/// `net10.0` → `.NET 10`, as the list of Visual Studio shows it.
pub fn framework_name(value: &str) -> Option<String> {
    let major = value.strip_prefix("net")?.strip_suffix(".0")?;
    major.parse::<u32>().ok().filter(|major| *major >= 5).map(|major| format!(".NET {major}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dotnet::templates::TemplateSource;

    pub(crate) fn template(identity: &str, name: &str, language: Language) -> Template {
        Template {
            identity: identity.into(),
            group_identity: None,
            short_name: identity.to_lowercase(),
            name: name.into(),
            description: format!("Descrição de {name}"),
            author: "Microsoft".into(),
            language,
            kind: TemplateKind::Project,
            classifications: vec![],
            platforms: vec![Platform::Linux, Platform::MacOs, Platform::Windows],
            project_type: ProjectType::Other,
            parameters: vec![],
            computed: Default::default(),
            source: TemplateSource::Sdk("10.0.16".into()),
            precedence: 0,
            source_name: None,
            primary_outputs: vec![],
            default_name: None,
        }
    }

    fn sample() -> Vec<Template> {
        let mut api = template("WebApi", "API Web do ASP.NET Core", Language::CSharp);
        api.platforms.extend([Platform::Web, Platform::Cloud]);
        api.project_type = ProjectType::Web;
        api.classifications = vec!["Web".into(), "API".into()];
        let mut library = template("ClassLib", "Biblioteca de Classes", Language::CSharp);
        library.project_type = ProjectType::Library;
        let mut fsharp = template("ConsoleF", "Aplicativo de Console", Language::FSharp);
        fsharp.project_type = ProjectType::Console;
        let mut console = template("Console", "Aplicativo de Console", Language::CSharp);
        console.project_type = ProjectType::Console;
        let mut other = template("Terceiro", "Aplicativo Avalonia", Language::CSharp);
        other.author = "AvaloniaUI".into();
        let mut item = template("Classe", "Classe", Language::CSharp);
        item.kind = TemplateKind::Item;
        projects(vec![other, api, fsharp, library, console, item])
    }

    fn names(templates: &[Template], query: &Query) -> Vec<String> {
        filter(templates, query)
            .iter()
            .map(|found| {
                let t = &templates[found.index];
                format!("{} {}", t.name, t.language.label())
            })
            .collect()
    }

    #[test]
    fn projects_drop_items_and_put_microsoft_first() {
        let list = sample();
        let order: Vec<&str> = list.iter().map(|t| t.identity.as_str()).collect();
        assert_eq!(order, ["WebApi", "Console", "ConsoleF", "ClassLib", "Terceiro"]);
    }

    #[test]
    fn projects_keep_the_highest_precedence_of_an_identity() {
        let mut old = template("WebApi", "Antigo", Language::CSharp);
        old.precedence = 1;
        let mut new = template("WebApi", "Novo", Language::CSharp);
        new.precedence = 10000;
        let list = projects(vec![new, old]);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Novo");
    }

    #[test]
    fn filters_and_search_combine() {
        let list = sample();
        let query = Query {
            text: "api".into(),
            language: Some(Language::CSharp),
            platform: Some(Platform::Linux),
            project_type: Some(ProjectType::Web),
        };
        assert_eq!(names(&list, &query), ["API Web do ASP.NET Core C#"]);
        let csharp = Query { language: Some(Language::CSharp), ..Query::default() };
        assert_eq!(names(&list, &csharp).len(), 4);
        let web = Query { platform: Some(Platform::Web), ..Query::default() };
        assert_eq!(names(&list, &web), ["API Web do ASP.NET Core C#"]);
        assert!(Query::default().is_default());
    }

    #[test]
    fn search_ignores_accents_and_highlights_the_name() {
        let list = sample();
        let query = Query { text: "bibliotéca".into(), ..Query::default() };
        let found = filter(&list, &query);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, vec![0..10]);
        // "Descrição de " has two letters of two bytes.
        assert_eq!(found[0].description, vec![15..25]);
    }

    #[test]
    fn name_hits_come_before_description_hits() {
        let mut list = sample();
        list[4].description = "Usa console também".into();
        let query = Query { text: "console".into(), ..Query::default() };
        let order = names(&list, &query);
        assert_eq!(order.last().unwrap(), "Aplicativo Avalonia C#");
    }

    #[test]
    fn filter_values_come_from_the_list() {
        let list = sample();
        assert_eq!(languages(&list), [Language::CSharp, Language::FSharp]);
        assert!(platforms(&list).contains(&Platform::Web));
        assert!(!platforms(&list).contains(&Platform::Android));
        assert_eq!(project_types(&list).len(), 4);
    }

    #[test]
    fn frameworks_up_to_the_sdk_without_windows_only() {
        let choice = |value: &str| Choice {
            value: value.into(),
            label: value.into(),
            description: String::new(),
        };
        let all: Vec<Choice> =
            ["net11.0", "net10.0", "net10.0-windows", "net9.0", "net481"].map(choice).to_vec();
        let kept: Vec<String> =
            supported_frameworks(&all, 10).into_iter().map(|choice| choice.value).collect();
        assert_eq!(kept, ["net10.0", "net9.0"]);
        assert_eq!(supported_frameworks(&all, 10)[0].label, ".NET 10");
        let windows = vec![choice("net10.0-windows")];
        assert_eq!(supported_frameworks(&windows, 10), windows);
    }
}
