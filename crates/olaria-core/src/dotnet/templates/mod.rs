//! Catalog of the `dotnet new` templates, read straight from the template packages, as Visual
//! Studio does.

pub mod catalog;
pub mod condition;
pub mod discovery;
pub mod instantiate;
pub mod manifest;
pub mod recent;

use std::{collections::BTreeMap, path::PathBuf};

use condition::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Language {
    CSharp,
    FSharp,
    VisualBasic,
    None,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::CSharp, Self::FSharp, Self::VisualBasic];

    pub fn parse(tag: &str) -> Self {
        match tag.trim().to_ascii_uppercase().as_str() {
            "C#" => Self::CSharp,
            "F#" => Self::FSharp,
            "VB" => Self::VisualBasic,
            _ => Self::None,
        }
    }

    /// Value of `--language` and of the chip on screen.
    pub fn label(self) -> &'static str {
        match self {
            Self::CSharp => "C#",
            Self::FSharp => "F#",
            Self::VisualBasic => "VB",
            Self::None => "",
        }
    }

    /// Extension of the project file.
    pub fn project_extension(self) -> &'static str {
        match self {
            Self::FSharp => "fsproj",
            Self::VisualBasic => "vbproj",
            Self::CSharp | Self::None => "csproj",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateKind {
    Project,
    Solution,
    Item,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Platform {
    Android,
    Cloud,
    Ios,
    Linux,
    MacOs,
    Web,
    Windows,
}

impl Platform {
    pub const ALL: [Self; 7] =
        [Self::Android, Self::Cloud, Self::Ios, Self::Linux, Self::MacOs, Self::Web, Self::Windows];

    pub fn label(self) -> &'static str {
        match self {
            Self::Android => "Android",
            Self::Cloud => "Nuvem",
            Self::Ios => "iOS",
            Self::Linux => "Linux",
            Self::MacOs => "macOS",
            Self::Web => "Web",
            Self::Windows => "Windows",
        }
    }

    fn parse(tag: &str) -> Option<Self> {
        Some(match tag.trim().to_ascii_lowercase().as_str() {
            "android" => Self::Android,
            "cloud" | "azure" => Self::Cloud,
            "ios" => Self::Ios,
            "linux" => Self::Linux,
            "macos" => Self::MacOs,
            "web" => Self::Web,
            "windows" => Self::Windows,
            _ => return None,
        })
    }
}

/// Third filter of the list, as in Visual Studio's "Todos os tipos de projeto".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProjectType {
    Test,
    Web,
    Desktop,
    Library,
    Console,
    Service,
    Cloud,
    Games,
    Other,
}

impl ProjectType {
    pub const ALL: [Self; 9] = [
        Self::Cloud,
        Self::Console,
        Self::Desktop,
        Self::Games,
        Self::Library,
        Self::Service,
        Self::Test,
        Self::Web,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Test => "Teste",
            Self::Web => "Web",
            Self::Desktop => "Área de Trabalho",
            Self::Library => "Biblioteca",
            Self::Console => "Console",
            Self::Service => "Serviço",
            Self::Cloud => "Nuvem",
            Self::Games => "Jogos",
            Self::Other => "Outros",
        }
    }

    /// First recognized classification, in the order of the spec (tests before web, and so on).
    fn of(classifications: &[String]) -> Self {
        let has = |names: &[&str]| {
            classifications
                .iter()
                .any(|tag| names.iter().any(|name| tag.eq_ignore_ascii_case(name)))
        };
        let order: [(&[&str], Self); 8] = [
            (&["Test"], Self::Test),
            (&["Web"], Self::Web),
            (&["Desktop", "WinForms", "WPF", "WinUI", "MAUI"], Self::Desktop),
            (&["Library"], Self::Library),
            (&["Console"], Self::Console),
            (&["Service", "Worker"], Self::Service),
            (&["Cloud"], Self::Cloud),
            (&["Games"], Self::Games),
        ];
        order.into_iter().find(|(names, _)| has(names)).map_or(Self::Other, |(_, kind)| kind)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateSource {
    /// Comes with the SDK; holds the folder version, such as `10.0.16`.
    Sdk(String),
    /// Installed with `dotnet new install`.
    Installed(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParameterKind {
    /// `invert`: the check box on screen is the opposite of the parameter (`DisableOpenAPI` shows
    /// as "Habilitar o suporte a OpenAPI").
    Bool {
        default: bool,
        invert: bool,
    },
    Choice {
        choices: Vec<Choice>,
        default: String,
    },
    Text {
        default: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub label: String,
    pub description: String,
    pub kind: ParameterKind,
    /// Shown on "Informações adicionais". Internal parameters stay hidden, as in Visual Studio.
    pub visible_in_ide: bool,
    /// `isEnabled`: condition on other parameters.
    pub enabled_when: Option<String>,
    /// Option of `dotnet new`, such as `--use-program-main`.
    pub option: String,
}

impl Parameter {
    /// Default value, as `dotnet new` receives it.
    pub fn default_value(&self) -> String {
        match &self.kind {
            ParameterKind::Bool { default, .. } => default.to_string(),
            ParameterKind::Choice { default, .. } | ParameterKind::Text { default } => {
                default.clone()
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub identity: String,
    pub group_identity: Option<String>,
    pub short_name: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub language: Language,
    pub kind: TemplateKind,
    pub classifications: Vec<String>,
    pub platforms: Vec<Platform>,
    pub project_type: ProjectType,
    pub parameters: Vec<Parameter>,
    /// Computed symbols (`"type": "computed"`), used by the conditions.
    pub computed: BTreeMap<String, String>,
    pub source: TemplateSource,
    pub precedence: i64,
    /// Name in the template files that becomes the project name.
    pub source_name: Option<String>,
    pub primary_outputs: Vec<String>,
    /// `defaultName`, such as `ConsoleApp1` or `WebApplication`.
    pub default_name: Option<String>,
}

/// The console app of OLARIA-001, offered when no template package could be read (an SDK
/// installed without them, or a test with a fake `dotnet`).
pub fn builtin_console() -> Template {
    let flag = |name: &str, label: &str, option: &str| Parameter {
        name: name.into(),
        label: label.into(),
        description: String::new(),
        kind: ParameterKind::Bool { default: false, invert: false },
        visible_in_ide: true,
        enabled_when: None,
        option: option.into(),
    };
    Template {
        identity: "Microsoft.Common.Console.CSharp".into(),
        group_identity: Some("Microsoft.Common.Console".into()),
        short_name: "console".into(),
        name: "Aplicativo do Console".into(),
        description: "Um projeto para criar um aplicativo de linha de comando que pode ser \
                      executado no .NET no Windows, Linux e macOS"
            .into(),
        author: "Microsoft".into(),
        language: Language::CSharp,
        kind: TemplateKind::Project,
        classifications: vec!["Console".into()],
        platforms: vec![Platform::Linux, Platform::MacOs, Platform::Windows],
        project_type: ProjectType::Console,
        parameters: vec![
            Parameter {
                kind: ParameterKind::Choice { choices: Vec::new(), default: String::new() },
                ..flag("Framework", "Estrutura", "--framework")
            },
            Parameter {
                kind: ParameterKind::Bool { default: false, invert: false },
                visible_in_ide: false,
                ..flag("skipRestore", "Ignorar restauração", "--no-restore")
            },
            flag("UseProgramMain", "Não usar instruções de nível superior", "--use-program-main"),
            flag("NativeAot", "Habilitar a publicação de AOT nativa", "--aot"),
        ],
        computed: BTreeMap::new(),
        source: TemplateSource::Sdk(String::new()),
        precedence: 0,
        source_name: Some("Company.ConsoleApplication1".into()),
        primary_outputs: vec!["Company.ConsoleApplication1.csproj".into(), "Program.cs".into()],
        default_name: Some("ConsoleApp1".into()),
    }
}

/// Values chosen on screen, by parameter name, as `dotnet new` receives them.
pub type Values = BTreeMap<String, String>;

impl Template {
    pub fn parameter(&self, name: &str) -> Option<&Parameter> {
        self.parameters.iter().find(|parameter| parameter.name.eq_ignore_ascii_case(name))
    }

    /// Name suggested on "Configurar seu novo projeto", as Visual Studio does: `WebApplication1`.
    pub fn suggested_name(&self) -> String {
        let base = self.default_name.clone().unwrap_or_else(|| "Projeto".into());
        match base.ends_with(|c: char| c.is_ascii_digit()) {
            true => base,
            false => format!("{base}1"),
        }
    }

    pub fn is_microsoft(&self) -> bool {
        self.author.eq_ignore_ascii_case("Microsoft")
    }

    /// The parameters shown on "Informações adicionais", Framework first.
    pub fn visible_parameters(&self) -> Vec<&Parameter> {
        let mut shown: Vec<&Parameter> =
            self.parameters.iter().filter(|parameter| parameter.visible_in_ide).collect();
        shown.sort_by_key(|parameter| !parameter.name.eq_ignore_ascii_case("Framework"));
        shown
    }

    /// Value of a symbol with the choices on screen: a parameter, or a computed symbol.
    pub fn value_of(&self, name: &str, values: &Values) -> Option<Value> {
        self.value_at(name, values, 0)
    }

    fn value_at(&self, name: &str, values: &Values, depth: usize) -> Option<Value> {
        if depth > 16 {
            return None;
        }
        if let Some(parameter) = self.parameter(name) {
            let text = values
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map_or_else(|| parameter.default_value(), |(_, value)| value.clone());
            return Some(match parameter.kind {
                ParameterKind::Bool { .. } => Value::Bool(text.eq_ignore_ascii_case("true")),
                _ => Value::Text(text),
            });
        }
        let (_, expression) =
            self.computed.iter().find(|(key, _)| key.eq_ignore_ascii_case(name))?;
        condition::evaluate(expression, &|other| self.value_at(other, values, depth + 1))
    }

    /// Whether the control of `parameter` is enabled. A condition that cannot be read enables it.
    pub fn is_enabled(&self, parameter: &Parameter, values: &Values) -> bool {
        parameter.enabled_when.as_deref().is_none_or(|expression| {
            condition::holds(expression, &|name| self.value_of(name, values)).unwrap_or(true)
        })
    }
}
