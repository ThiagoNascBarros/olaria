//! Reading of `.template.config/template.json`, `ide.host.json`, `dotnetcli.host.json` and of the
//! Portuguese translations that the Microsoft templates bring.

use std::collections::BTreeMap;

use serde_json::{Map, Value as Json};

use super::{
    Choice, Language, Parameter, ParameterKind, Platform, ProjectType, Template, TemplateKind,
    TemplateSource,
};

/// The files of one template, as text.
#[derive(Debug, Default, Clone, Copy)]
pub struct ManifestFiles<'a> {
    pub template: &'a str,
    pub ide_host: Option<&'a str>,
    pub cli_host: Option<&'a str>,
    /// `.template.config/localize/templatestrings.pt-BR.json`.
    pub localized: Option<&'a str>,
    /// `.template.config/pt-BR/strings.json` (texts of `ide.host.json`).
    pub ide_strings: Option<&'a str>,
}

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("template.json inválido: {0}")]
    Json(#[from] serde_json::Error),
    #[error("template.json sem {0}")]
    Missing(&'static str),
}

/// Removes `//` and `/* */` comments and trailing commas outside strings, and the BOM.
///
/// The template files are "JSON with comments", which `serde_json` does not accept.
pub fn lenient(text: &str) -> String {
    let chars: Vec<char> = text.trim_start_matches('\u{feff}').chars().collect();
    let mut out = String::with_capacity(chars.len());
    let mut at = 0;
    let mut in_string = false;
    while at < chars.len() {
        let letter = chars[at];
        let next = chars.get(at + 1).copied();
        if in_string {
            out.push(letter);
            if letter == '\\' {
                out.extend(next);
                at += 1;
            } else if letter == '"' {
                in_string = false;
            }
        } else if letter == '"' {
            in_string = true;
            out.push(letter);
        } else if letter == '/' && next == Some('/') {
            at = (at..chars.len()).find(|&end| chars[end] == '\n').unwrap_or(chars.len());
            continue;
        } else if letter == '/' && next == Some('*') {
            let close = (at + 2..chars.len().saturating_sub(1))
                .find(|&end| chars[end] == '*' && chars[end + 1] == '/');
            at = close.map_or(chars.len(), |end| end + 2);
            continue;
        } else if letter == ',' {
            let following = chars[at + 1..].iter().find(|c| !c.is_whitespace());
            if !matches!(following, Some('}' | ']')) {
                out.push(letter);
            }
        } else {
            out.push(letter);
        }
        at += 1;
    }
    out
}

fn read(text: &str) -> Result<Json, serde_json::Error> {
    serde_json::from_str(&lenient(text))
}

/// Key lookup ignoring case: the templates write `datatype` and `dataType`.
fn get<'a>(object: &'a Map<String, Json>, key: &str) -> Option<&'a Json> {
    object.get(key).or_else(|| {
        object.iter().find(|(name, _)| name.eq_ignore_ascii_case(key)).map(|(_, value)| value)
    })
}

fn text<'a>(object: &'a Map<String, Json>, key: &str) -> Option<&'a str> {
    get(object, key)?.as_str()
}

fn truth(value: Option<&Json>) -> Option<bool> {
    match value? {
        Json::Bool(value) => Some(*value),
        Json::String(text) => text.parse().ok(),
        _ => None,
    }
}

/// `_` marks the access key in Visual Studio ("Do not use _top-level statements").
fn without_access_key(label: &str) -> String {
    match label.find('_') {
        Some(at) if label[at + 1..].starts_with(char::is_alphanumeric) => {
            format!("{}{}", &label[..at], &label[at + 1..])
        }
        _ => label.to_owned(),
    }
}

struct Strings {
    template: BTreeMap<String, String>,
    ide: BTreeMap<String, String>,
}

impl Strings {
    fn read(files: &ManifestFiles) -> Self {
        let flat = |text: Option<&str>, nested: Option<&str>| {
            let json = text.and_then(|text| read(text).ok());
            let object = match (json, nested) {
                (Some(Json::Object(mut object)), Some(key)) => match object.remove(key) {
                    Some(Json::Object(inner)) => inner,
                    _ => Map::new(),
                },
                (Some(Json::Object(object)), None) => object,
                _ => Map::new(),
            };
            object
                .into_iter()
                .filter_map(|(key, value)| Some((key, value.as_str()?.to_owned())))
                .collect()
        };
        Self {
            template: flat(files.localized, None),
            ide: flat(files.ide_strings, Some("strings")),
        }
    }

    fn template(&self, key: &str) -> Option<String> {
        self.template.get(key).cloned()
    }
}

fn fallback_label(name: &str) -> String {
    match name.to_ascii_lowercase().as_str() {
        "framework" => "Estrutura".into(),
        "auth" => "Tipo de autenticação".into(),
        "nohttps" => "Configurar para HTTPS".into(),
        _ => name.to_owned(),
    }
}

/// Reads one template. Templates of a kind other than project are read too, and the catalog drops
/// them.
pub fn parse(files: &ManifestFiles, source: TemplateSource) -> Result<Template, ManifestError> {
    let Json::Object(root) = read(files.template)? else {
        return Err(ManifestError::Missing("objeto"));
    };
    let ide = files.ide_host.and_then(|text| read(text).ok());
    let ide = ide.as_ref().and_then(Json::as_object);
    let cli = files.cli_host.and_then(|text| read(text).ok());
    let cli_symbols = cli.as_ref().and_then(|cli| get(cli.as_object()?, "symbolInfo")?.as_object());
    let strings = Strings::read(files);

    let identity = text(&root, "identity").ok_or(ManifestError::Missing("identity"))?.to_owned();
    let short_name = match get(&root, "shortName") {
        Some(Json::String(name)) => name.clone(),
        Some(Json::Array(names)) => names.first().and_then(Json::as_str).unwrap_or("").to_owned(),
        _ => String::new(),
    };
    let tags = get(&root, "tags").and_then(Json::as_object);
    let tag = |key| tags.and_then(|tags| text(tags, key)).unwrap_or("");
    let kind = match tag("type").to_ascii_lowercase().as_str() {
        "project" => TemplateKind::Project,
        "solution" => TemplateKind::Solution,
        "item" => TemplateKind::Item,
        _ => TemplateKind::Other,
    };

    let mut classifications: Vec<String> = get(&root, "classifications")
        .and_then(Json::as_array)
        .map(|list| list.iter().filter_map(Json::as_str).map(str::to_owned).collect())
        .unwrap_or_default();
    let mut extra_platforms = Vec::new();
    for change in ide.and_then(|ide| get(ide, "tags")?.as_array()).into_iter().flatten() {
        let Some(change) = change.as_object() else { continue };
        let list = |key| -> Vec<String> {
            get(change, key)
                .and_then(Json::as_array)
                .map(|list| list.iter().filter_map(Json::as_str).map(str::to_owned).collect())
                .unwrap_or_default()
        };
        match text(change, "type") {
            Some("platform") => extra_platforms.extend(list("add")),
            Some("projectType") => {
                let removed = list("remove");
                classifications.retain(|tag| !removed.contains(tag));
                classifications.extend(list("add"));
            }
            _ => {}
        }
    }

    let symbols = get(&root, "symbols").and_then(Json::as_object);
    let infos: Vec<&Map<String, Json>> = ide
        .and_then(|ide| get(ide, "symbolInfo")?.as_array())
        .map(|list| list.iter().filter_map(Json::as_object).collect())
        .unwrap_or_default();
    let https = ide.and_then(|ide| text(ide, "disableHttpsSymbol"));
    let mut parameters = Vec::new();
    let mut computed = BTreeMap::new();
    for (name, symbol) in symbols.into_iter().flatten() {
        let Some(symbol) = symbol.as_object() else { continue };
        match text(symbol, "type") {
            Some("parameter") => {}
            Some("computed") => {
                if let Some(value) = text(symbol, "value") {
                    computed.insert(name.clone(), value.to_owned());
                }
                continue;
            }
            _ => continue,
        }
        let info = infos.iter().find(|info| text(info, "id") == Some(name.as_str()));
        let cli_name = cli_symbols
            .and_then(|symbols| get(symbols, name)?.as_object())
            .and_then(|info| text(info, "longName"));
        parameters.push(parameter(name, symbol, info.copied(), cli_name, https, &strings));
    }
    if let Some(parameter) = https.and_then(|name| parameters.iter_mut().find(|p| p.name == name))
        && computed.contains_key("RequiresHttps")
    {
        parameter.enabled_when.get_or_insert_with(|| "!RequiresHttps".into());
    }

    let project_type = ProjectType::of(&classifications);
    let platforms = platforms(&classifications, &extra_platforms, project_type);
    let primary_outputs = get(&root, "primaryOutputs")
        .and_then(Json::as_array)
        .map(|list| {
            list.iter().filter_map(|output| text(output.as_object()?, "path")).map(str::to_owned)
        })
        .into_iter()
        .flatten()
        .collect();
    let precedence = match get(&root, "precedence") {
        Some(Json::Number(number)) => number.as_i64().unwrap_or(0),
        Some(Json::String(text)) => text.parse().unwrap_or(0),
        _ => 0,
    };

    Ok(Template {
        name: strings
            .template("name")
            .or_else(|| text(&root, "name").map(str::to_owned))
            .unwrap_or_else(|| short_name.clone()),
        description: strings
            .template("description")
            .or_else(|| text(&root, "description").map(str::to_owned))
            .unwrap_or_default(),
        author: text(&root, "author").unwrap_or("").to_owned(),
        group_identity: text(&root, "groupIdentity").map(str::to_owned),
        language: Language::parse(tag("language")),
        project_type,
        source_name: text(&root, "sourceName").map(str::to_owned),
        default_name: text(&root, "defaultName").map(str::to_owned),
        identity,
        short_name,
        kind,
        classifications,
        platforms,
        parameters,
        computed,
        source,
        precedence,
        primary_outputs,
    })
}

fn parameter(
    name: &str,
    symbol: &Map<String, Json>,
    info: Option<&Map<String, Json>>,
    cli_name: Option<&str>,
    https: Option<&str>,
    strings: &Strings,
) -> Parameter {
    let localized = |key: &str| strings.template(&format!("symbols/{name}/{key}"));
    let ide_text = |key: &str| {
        let text = info.and_then(|info| text(get(info, key)?.as_object()?, "text"));
        strings.ide.get(&format!("parameter.{name}.{key}")).cloned().or(text.map(str::to_owned))
    };
    let is_https = https == Some(name);
    let invert = is_https || truth(info.and_then(|info| get(info, "invertBoolean"))) == Some(true);
    let label = if is_https {
        "Configurar para HTTPS".to_owned()
    } else {
        ide_text("name")
            .or_else(|| localized("displayName"))
            .or_else(|| text(symbol, "displayName").map(str::to_owned))
            .unwrap_or_else(|| fallback_label(name))
    };
    // The text of the option tells what turns HTTPS off; the box on screen turns it on.
    let description = if is_https { Some(String::new()) } else { None };
    let description = description
        .or_else(|| ide_text("description"))
        .or_else(|| localized("description"))
        .or_else(|| text(symbol, "description").map(str::to_owned))
        .unwrap_or_default();

    let declared = text(symbol, "defaultValue").unwrap_or("");
    let kind = match text(symbol, "datatype").unwrap_or("string").to_ascii_lowercase().as_str() {
        "bool" | "boolean" => {
            let mut default = declared.eq_ignore_ascii_case("true");
            // `ide.host.json` gives the default as shown on screen, already inverted.
            if let Some(shown) = truth(info.and_then(|info| get(info, "defaultValue"))) {
                default = shown != invert;
            }
            ParameterKind::Bool { default, invert }
        }
        "choice" => {
            let choices: Vec<Choice> = get(symbol, "choices")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
                .filter_map(|choice| {
                    let choice = choice.as_object()?;
                    let value = text(choice, "choice")?.to_owned();
                    let local = |key: &str| localized(&format!("choices/{value}/{key}"));
                    let description = local("description")
                        .or_else(|| text(choice, "description").map(str::to_owned))
                        .unwrap_or_default();
                    let label = local("displayName")
                        .or_else(|| text(choice, "displayName").map(str::to_owned))
                        .or_else(|| (!description.is_empty()).then(|| description.clone()))
                        .unwrap_or_else(|| value.clone());
                    Some(Choice { value, label, description })
                })
                .collect();
            let default = if declared.is_empty() {
                choices.first().map(|choice| choice.value.clone()).unwrap_or_default()
            } else {
                declared.to_owned()
            };
            ParameterKind::Choice { choices, default }
        }
        _ => ParameterKind::Text { default: declared.to_owned() },
    };

    let shown_by_ide = truth(info.and_then(|info| get(info, "isVisible"))) == Some(true);
    let well_known = ["Framework", "auth"].iter().any(|known| known.eq_ignore_ascii_case(name));
    Parameter {
        name: name.to_owned(),
        label: without_access_key(&label),
        description,
        visible_in_ide: shown_by_ide || is_https || well_known,
        enabled_when: text(symbol, "isEnabled").map(str::to_owned),
        option: format!("--{}", cli_name.map_or_else(|| kebab(name), str::to_owned)),
        kind,
    }
}

/// Name of the `dotnet new` option when `dotnetcli.host.json` gives none: `NoHttps` → `no-https`.
fn kebab(name: &str) -> String {
    let mut out = String::new();
    let mut previous: Option<char> = None;
    for letter in name.chars() {
        if letter.is_uppercase() && previous.is_some_and(|c| c.is_lowercase() || c.is_ascii_digit())
        {
            out.push('-');
        }
        out.extend(letter.to_lowercase());
        previous = Some(letter);
    }
    out
}

/// Platforms of the second filter. "Web" in the tags of a test project means it can test web
/// apps, so the Web and Cloud platforms come only from web templates.
fn platforms(classifications: &[String], extra: &[String], kind: ProjectType) -> Vec<Platform> {
    let has = |name: &str| classifications.iter().any(|tag| tag.eq_ignore_ascii_case(name));
    let mut platforms: Vec<Platform> = classifications
        .iter()
        .chain(extra)
        .filter_map(|tag| Platform::parse(tag))
        .filter(|platform| !matches!(platform, Platform::Web | Platform::Cloud))
        .collect();
    if ["WinForms", "WPF", "WinUI", "UWP"].iter().any(|name| has(name)) {
        platforms.push(Platform::Windows);
    } else if platforms.is_empty() {
        platforms.extend([Platform::Linux, Platform::MacOs, Platform::Windows]);
    }
    if kind == ProjectType::Web || has("Cloud") {
        platforms.extend([Platform::Web, Platform::Cloud]);
    }
    platforms.sort();
    platforms.dedup();
    platforms
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/templates");

    fn fixture(dir: &str, file: &str) -> Option<String> {
        std::fs::read_to_string(format!("{FIXTURES}/{dir}/.template.config/{file}")).ok()
    }

    fn load(dir: &str) -> Template {
        let template = fixture(dir, "template.json").unwrap();
        let ide_host = fixture(dir, "ide.host.json");
        let cli_host = fixture(dir, "dotnetcli.host.json");
        let localized = fixture(dir, "localize/templatestrings.pt-BR.json");
        let ide_strings = fixture(dir, "pt-BR/strings.json");
        let files = ManifestFiles {
            template: &template,
            ide_host: ide_host.as_deref(),
            cli_host: cli_host.as_deref(),
            localized: localized.as_deref(),
            ide_strings: ide_strings.as_deref(),
        };
        parse(&files, TemplateSource::Sdk("10.0.16".into())).unwrap()
    }

    #[test]
    fn lenient_drops_comments_and_trailing_commas_but_not_strings() {
        let text =
            "\u{feff}{ \"a\": \"x // y\", // nota\n \"b\": [1, 2,], /* c */ \"d\": \"/*\" ,}";
        let json: Json = serde_json::from_str(&lenient(text)).unwrap();
        assert_eq!(json["a"], "x // y");
        assert_eq!(json["b"], serde_json::json!([1, 2]));
        assert_eq!(json["d"], "/*");
    }

    #[test]
    fn web_api_reads_portuguese_texts_and_ide_parameters() {
        let api = load("WebApi-CSharp");
        assert_eq!(api.identity, "Microsoft.Web.WebApi.CSharp.10.0");
        assert_eq!(api.short_name, "webapi");
        assert_eq!(api.name, "API Web do ASP.NET Core");
        assert!(api.description.starts_with("Um modelo de projeto"));
        assert_eq!(api.language, Language::CSharp);
        assert_eq!(api.kind, TemplateKind::Project);
        assert_eq!(api.project_type, ProjectType::Web);
        assert!(api.platforms.contains(&Platform::Linux));
        assert!(api.platforms.contains(&Platform::Web));

        let shown: Vec<&str> =
            api.visible_parameters().iter().map(|parameter| parameter.label.as_str()).collect();
        assert_eq!(shown[0], "Estrutura");
        for label in ["Configurar para HTTPS", "Habilitar o suporte a OpenAPI", "Usar controles"] {
            assert!(shown.contains(&label), "{label} em {shown:?}");
        }
        assert!(!shown.iter().any(|label| label.contains("ClientId")));

        let openapi = api.parameter("DisableOpenAPI").unwrap();
        assert_eq!(openapi.kind, ParameterKind::Bool { default: false, invert: true });
        let controllers = api.parameter("UseMinimalAPIs").unwrap();
        assert_eq!(controllers.kind, ParameterKind::Bool { default: true, invert: true });
        assert_eq!(api.parameter("UseProgramMain").unwrap().option, "--use-program-main");
        assert_eq!(api.primary_outputs, ["Company.WebApplication1.csproj"]);
        assert_eq!(api.source_name.as_deref(), Some("Company.WebApplication1"));
        assert_eq!(api.suggested_name(), "WebApplication1");
    }

    #[test]
    fn https_is_disabled_when_the_authentication_requires_it() {
        let api = load("WebApi-CSharp");
        let https = api.parameter("NoHttps").unwrap();
        let mut values = super::super::Values::new();
        assert!(api.is_enabled(https, &values));
        values.insert("auth".into(), "SingleOrg".into());
        assert!(!api.is_enabled(https, &values));
    }

    #[test]
    fn console_keeps_its_options() {
        let console = load("ConsoleApplication-CSharp");
        assert_eq!(console.short_name, "console");
        assert_eq!(console.suggested_name(), "ConsoleApp1");
        assert_eq!(console.project_type, ProjectType::Console);
        assert!(!console.classifications.iter().any(|tag| tag == "Common"));
        assert_eq!(console.parameter("NativeAot").unwrap().option, "--aot");
        assert_eq!(console.parameter("skipRestore").unwrap().option, "--no-restore");
        assert!(console.parameter("NativeAot").unwrap().visible_in_ide);
        assert!(!console.parameter("langVersion").unwrap().visible_in_ide);
    }

    #[test]
    fn class_library_and_xunit_are_classified() {
        let library = load("ClassLibrary-CSharp");
        assert_eq!(library.project_type, ProjectType::Library);
        let xunit = load("XUnit-CSharp");
        assert_eq!(xunit.project_type, ProjectType::Test);
        assert_eq!(xunit.platforms, [Platform::Linux, Platform::MacOs, Platform::Windows]);
    }

    #[test]
    fn mstest_condition_with_bare_words_enables_the_profile() {
        let mstest = load("MSTest-CSharp");
        let profile = mstest.parameter("ExtensionsProfile").unwrap();
        let mut values = super::super::Values::new();
        values.insert("UseMSTestSdk".into(), "true".into());
        values.insert("TestRunner".into(), "Microsoft.Testing.Platform".into());
        assert!(mstest.is_enabled(profile, &values));
        values.insert("UseMSTestSdk".into(), "false".into());
        assert!(!mstest.is_enabled(profile, &values));
    }

    #[test]
    fn option_names_default_to_kebab_case() {
        assert_eq!(kebab("NoHttps"), "no-https");
        assert_eq!(kebab("UseMinimalAPIs"), "use-minimal-apis");
        assert_eq!(kebab("auth"), "auth");
        assert_eq!(load("WebApi-CSharp").parameter("NoHttps").unwrap().option, "--no-https");
        assert_eq!(load("MSTest-CSharp").parameter("UseMSTestSdk").unwrap().option, "--sdk");
    }

    #[test]
    fn access_key_marks_are_removed() {
        assert_eq!(
            without_access_key("Do not use _top-level statements"),
            "Do not use top-level statements"
        );
        assert_eq!(without_access_key("snake_"), "snake_");
    }
}
