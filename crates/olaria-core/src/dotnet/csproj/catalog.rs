//! The properties the screen shows, page by page, as in the Visual Studio Project Designer.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Application,
    Build,
    Package,
    CodeAnalysis,
    Debug,
}

impl Page {
    pub const ALL: [Page; 5] =
        [Page::Application, Page::Build, Page::Package, Page::CodeAnalysis, Page::Debug];

    pub fn label(self) -> &'static str {
        match self {
            Page::Application => "Aplicação",
            Page::Build => "Build",
            Page::Package => "Pacote",
            Page::CodeAnalysis => "Análise de código",
            Page::Debug => "Depurar",
        }
    }
}

/// How the value is edited. Choices are (MSBuild value, label).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// `true` / `false`.
    Check,
    Choice(&'static [(&'static str, &'static str)]),
    /// A list that also takes values typed by hand.
    EditableChoice(&'static [(&'static str, &'static str)]),
    Text,
    File,
    Folder,
    /// The command of a `PreBuild`/`PostBuild` target, not a property.
    BuildEvent,
    /// The `<Using>` items.
    Usings,
    /// Link to the `launchSettings.json` profiles.
    LaunchProfiles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropertySpec {
    /// MSBuild element (or target name for build events).
    pub name: &'static str,
    pub page: Page,
    pub section: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub control: Control,
    /// Can have a value per configuration (Debug, Release...).
    pub per_config: bool,
}

const OUTPUT_TYPES: &[(&str, &str)] = &[
    ("Exe", "Aplicativo de console"),
    ("Library", "Biblioteca de classes"),
    ("WinExe", "Aplicativo do Windows"),
];
const FRAMEWORKS: &[(&str, &str)] = &[
    ("net10.0", ".NET 10.0"),
    ("net9.0", ".NET 9.0"),
    ("net8.0", ".NET 8.0"),
    ("netstandard2.1", ".NET Standard 2.1"),
    ("netstandard2.0", ".NET Standard 2.0"),
];
const NULLABLE: &[(&str, &str)] = &[
    ("enable", "Habilitar"),
    ("disable", "Desabilitar"),
    ("warnings", "Avisos"),
    ("annotations", "Anotações"),
];
const PLATFORMS: &[(&str, &str)] =
    &[("AnyCPU", "Any CPU"), ("x64", "x64"), ("arm64", "ARM64"), ("x86", "x86")];
const DEBUG_TYPES: &[(&str, &str)] =
    &[("portable", "Portátil"), ("embedded", "Inserido"), ("none", "Nenhum")];
const WARNING_LEVELS: &[(&str, &str)] = &[
    ("0", "0"),
    ("1", "1"),
    ("2", "2"),
    ("3", "3"),
    ("4", "4"),
    ("5", "5"),
    ("6", "6"),
    ("7", "7"),
    ("8", "8"),
    ("9", "9"),
    ("9999", "9999"),
];
const LANG_VERSIONS: &[(&str, &str)] = &[
    ("default", "Padrão"),
    ("latest", "Mais recente"),
    ("preview", "Prévia"),
    ("14", "C# 14"),
    ("13", "C# 13"),
    ("12", "C# 12"),
];
const SYMBOL_FORMATS: &[(&str, &str)] = &[("snupkg", "snupkg"), ("symbols.nupkg", "symbols.nupkg")];
const ANALYSIS_LEVELS: &[(&str, &str)] = &[
    ("latest", "Mais recente"),
    ("latest-recommended", "Mais recente (recomendado)"),
    ("latest-all", "Mais recente (todos)"),
    ("latest-minimum", "Mais recente (mínimo)"),
    ("preview", "Prévia"),
];

macro_rules! spec {
    ($page:ident, $section:literal, $name:literal, $label:literal, $description:literal, $control:expr) => {
        spec!($page, $section, $name, $label, $description, $control, false)
    };
    ($page:ident, $section:literal, $name:literal, $label:literal, $description:literal, $control:expr, $per:expr) => {
        PropertySpec {
            name: $name,
            page: Page::$page,
            section: $section,
            label: $label,
            description: $description,
            control: $control,
            per_config: $per,
        }
    };
}

use Control::*;

/// Every property, in screen order.
pub static CATALOG: &[PropertySpec] = &[
    spec!(
        Application,
        "Geral",
        "OutputType",
        "Tipo de saída",
        "Especifica o tipo de aplicativo a ser compilado.",
        Choice(OUTPUT_TYPES)
    ),
    spec!(
        Application,
        "Geral",
        "TargetFramework",
        "Estrutura de destino",
        "Especifica a versão do .NET que o aplicativo usa. Vários valores separados por ponto e vírgula.",
        EditableChoice(FRAMEWORKS)
    ),
    spec!(
        Application,
        "Geral",
        "StartupObject",
        "Objeto de inicialização",
        "Define o ponto de entrada quando o projeto tem mais de um método Main.",
        Text
    ),
    spec!(
        Application,
        "Geral",
        "AssemblyName",
        "Nome do assembly",
        "Especifica o nome do arquivo de saída que conterá o manifesto do assembly.",
        Text
    ),
    spec!(
        Application,
        "Geral",
        "RootNamespace",
        "Namespace padrão",
        "Especifica o namespace base dos arquivos adicionados ao projeto.",
        Text
    ),
    spec!(
        Application,
        "Geral",
        "ImplicitUsings",
        "Usings implícitos",
        "Habilita usings globais implícitos para o tipo de projeto.",
        Choice(&[("enable", "Habilitar"), ("disable", "Desabilitar")])
    ),
    spec!(
        Application,
        "Geral",
        "Nullable",
        "Nullable",
        "Especifica o contexto anulável do C# em todo o projeto.",
        Choice(NULLABLE)
    ),
    spec!(
        Application,
        "Using globais",
        "Using",
        "Using globais",
        "Namespaces importados em todos os arquivos do projeto.",
        Usings
    ),
    spec!(
        Application,
        "Recursos",
        "ApplicationIcon",
        "Ícone",
        "Define o arquivo .ico usado como ícone do programa.",
        File
    ),
    spec!(
        Build,
        "Geral",
        "DefineConstants",
        "Símbolos de compilação condicional",
        "Especifica os símbolos para compilação condicional, separados por ponto e vírgula.",
        Text,
        true
    ),
    spec!(
        Build,
        "Geral",
        "PlatformTarget",
        "Destino da plataforma",
        "Especifica o processador de destino do arquivo de saída.",
        Choice(PLATFORMS),
        true
    ),
    spec!(
        Build,
        "Geral",
        "AllowUnsafeBlocks",
        "Permitir código não seguro",
        "Permite compilar código que usa a palavra-chave unsafe.",
        Check,
        true
    ),
    spec!(
        Build,
        "Geral",
        "Optimize",
        "Otimizar código",
        "Habilita as otimizações do compilador para um arquivo de saída menor e mais rápido.",
        Check,
        true
    ),
    spec!(
        Build,
        "Geral",
        "DebugType",
        "Símbolos de depuração",
        "Especifica o tipo de símbolos gerados durante o build.",
        Choice(DEBUG_TYPES),
        true
    ),
    spec!(
        Build,
        "Erros e avisos",
        "WarningLevel",
        "Nível de aviso",
        "Especifica o nível dos avisos do compilador.",
        Choice(WARNING_LEVELS),
        true
    ),
    spec!(
        Build,
        "Erros e avisos",
        "TreatWarningsAsErrors",
        "Tratar avisos como erros",
        "Faz o compilador tratar todos os avisos como erros.",
        Check,
        true
    ),
    spec!(
        Build,
        "Erros e avisos",
        "NoWarn",
        "Suprimir avisos",
        "Impede o compilador de gerar os avisos indicados, separados por ponto e vírgula.",
        Text,
        true
    ),
    spec!(
        Build,
        "Erros e avisos",
        "WarningsAsErrors",
        "Avisos como erros específicos",
        "Trata os avisos indicados como erros, separados por ponto e vírgula.",
        Text,
        true
    ),
    spec!(
        Build,
        "Saída",
        "BaseOutputPath",
        "Caminho de saída base",
        "Especifica a pasta base dos arquivos de saída do build.",
        Folder
    ),
    spec!(
        Build,
        "Saída",
        "GenerateDocumentationFile",
        "Gerar documentação XML",
        "Gera um arquivo com a documentação da API.",
        Check,
        true
    ),
    spec!(
        Build,
        "Saída",
        "ProduceReferenceAssembly",
        "Assemblies de referência",
        "Produz um assembly de referência com a API pública.",
        Check
    ),
    spec!(
        Build,
        "Eventos",
        "PreBuild",
        "Evento antes do build",
        "Comandos executados antes do build começar.",
        BuildEvent
    ),
    spec!(
        Build,
        "Eventos",
        "PostBuild",
        "Evento depois do build",
        "Comandos executados depois que o build termina.",
        BuildEvent
    ),
    spec!(
        Build,
        "Publicar",
        "PublishAot",
        "Publicação AOT nativa",
        "Publica um executável nativo, sem o JIT.",
        Check
    ),
    spec!(
        Build,
        "Publicar",
        "PublishSingleFile",
        "Arquivo único",
        "Publica o aplicativo num único arquivo.",
        Check
    ),
    spec!(
        Build,
        "Publicar",
        "PublishTrimmed",
        "Cortar código não usado",
        "Remove do resultado publicado o código que não é usado.",
        Check
    ),
    spec!(
        Build,
        "Avançado",
        "LangVersion",
        "Versão da linguagem",
        "Especifica a versão do C# aceita pelo compilador.",
        EditableChoice(LANG_VERSIONS)
    ),
    spec!(
        Build,
        "Avançado",
        "CheckForOverflowUnderflow",
        "Verificar overflow aritmético",
        "Lança exceções quando a aritmética de inteiros estoura.",
        Check,
        true
    ),
    spec!(
        Build,
        "Avançado",
        "Deterministic",
        "Build determinístico",
        "Produz a mesma saída a partir das mesmas entradas.",
        Check
    ),
    spec!(
        Package,
        "Geral",
        "GeneratePackageOnBuild",
        "Gerar pacote NuGet no build",
        "Gera o pacote a cada build.",
        Check
    ),
    spec!(
        Package,
        "Geral",
        "PackageId",
        "ID do pacote",
        "O identificador do pacote, único no nuget.org.",
        Text
    ),
    spec!(
        Package,
        "Geral",
        "Version",
        "Versão",
        "A versão do pacote, no formato SemVer (1.2.3 ou 1.2.3-beta).",
        Text
    ),
    spec!(Package, "Geral", "Authors", "Autores", "Lista de autores separados por vírgula.", Text),
    spec!(Package, "Geral", "Company", "Empresa", "O nome da empresa.", Text),
    spec!(Package, "Geral", "Product", "Produto", "O nome do produto.", Text),
    spec!(
        Package,
        "Geral",
        "Description",
        "Descrição",
        "A descrição do pacote mostrada nas buscas.",
        Text
    ),
    spec!(Package, "Geral", "Copyright", "Copyright", "O aviso de copyright do pacote.", Text),
    spec!(Package, "Geral", "PackageProjectUrl", "URL do projeto", "A página do projeto.", Text),
    spec!(
        Package,
        "Geral",
        "RepositoryUrl",
        "Repositório",
        "O endereço do repositório de código.",
        Text
    ),
    spec!(
        Package,
        "Geral",
        "PackageTags",
        "Marcas",
        "Palavras-chave separadas por ponto e vírgula.",
        Text
    ),
    spec!(
        Package,
        "Geral",
        "PackageReleaseNotes",
        "Notas da versão",
        "O que mudou nesta versão do pacote.",
        Text
    ),
    spec!(
        Package,
        "Geral",
        "PackageReadmeFile",
        "Leiame",
        "O arquivo Markdown mostrado na página do pacote.",
        File
    ),
    spec!(Package, "Geral", "PackageIcon", "Ícone do pacote", "A imagem do pacote.", File),
    spec!(
        Package,
        "Licença",
        "PackageLicenseExpression",
        "Expressão de licença",
        "Uma expressão SPDX, como MIT ou Apache-2.0.",
        Text
    ),
    spec!(
        Package,
        "Licença",
        "PackageLicenseFile",
        "Arquivo de licença",
        "O arquivo com a licença, incluído no pacote.",
        File
    ),
    spec!(
        Package,
        "Símbolos",
        "IncludeSymbols",
        "Pacote de símbolos",
        "Gera também o pacote de símbolos de depuração.",
        Check
    ),
    spec!(
        Package,
        "Símbolos",
        "SymbolPackageFormat",
        "Formato dos símbolos",
        "O formato do pacote de símbolos.",
        Choice(SYMBOL_FORMATS)
    ),
    spec!(
        CodeAnalysis,
        "Geral",
        "RunAnalyzersDuringBuild",
        "Executar no build",
        "Executa os analisadores durante o build.",
        Check
    ),
    spec!(
        CodeAnalysis,
        "Geral",
        "RunAnalyzersDuringLiveAnalysis",
        "Executar em tempo real",
        "Executa os analisadores enquanto você digita.",
        Check
    ),
    spec!(
        CodeAnalysis,
        "Geral",
        "EnableNETAnalyzers",
        "Analisadores .NET",
        "Habilita os analisadores de qualidade de código do .NET.",
        Check
    ),
    spec!(
        CodeAnalysis,
        "Geral",
        "AnalysisLevel",
        "Nível de análise",
        "O conjunto de regras habilitado.",
        EditableChoice(ANALYSIS_LEVELS)
    ),
    spec!(
        CodeAnalysis,
        "Geral",
        "EnforceCodeStyleInBuild",
        "Impor estilo no build",
        "Gera os avisos de estilo de código também no build.",
        Check
    ),
    spec!(
        Debug,
        "Geral",
        "launchSettings",
        "Perfis de inicialização",
        "Abrir a interface de perfis de inicialização de depuração.",
        LaunchProfiles
    ),
];

/// The spec of an MSBuild property, if the screen shows it.
pub fn spec(name: &str) -> Option<&'static PropertySpec> {
    CATALOG.iter().find(|spec| spec.name.eq_ignore_ascii_case(name))
}

/// The sections of a page, in screen order.
pub fn sections(page: Page) -> Vec<&'static str> {
    let mut sections: Vec<&'static str> = Vec::new();
    for spec in CATALOG.iter().filter(|spec| spec.page == page) {
        if !sections.contains(&spec.section) {
            sections.push(spec.section);
        }
    }
    sections
}

/// The MSBuild properties to evaluate (everything but build events, items and links).
pub fn evaluated_names() -> Vec<&'static str> {
    CATALOG
        .iter()
        .filter(|spec| !matches!(spec.control, BuildEvent | Usings | LaunchProfiles))
        .map(|spec| spec.name)
        .collect()
}

static SEMVER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)(\.(0|[1-9]\d*))?(\.(0|[1-9]\d*))?(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$").ok()
});
static NAMESPACE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^@?[\p{L}_][\p{L}\p{N}_]*(\.@?[\p{L}_][\p{L}\p{N}_]*)*$").ok());
static FRAMEWORK: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"^(net\d+\.\d+(-[a-z]+(\d+(\.\d+)*)?)?|netstandard\d\.\d|netcoreapp\d\.\d|net\d{2,3})$",
    )
    .ok()
});

fn matches(regex: &LazyLock<Option<Regex>>, text: &str) -> bool {
    regex.as_ref().is_some_and(|r| r.is_match(text))
}

/// Checks a value before writing it; the message goes under the field. Empty values are allowed:
/// they remove the property.
pub fn validate(name: &str, value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() || value.contains("$(") {
        return Ok(());
    }
    match name {
        "Version" if !matches(&SEMVER, value) => {
            Err("Use o formato SemVer, como 1.2.3 ou 1.2.3-beta.".to_owned())
        }
        "RootNamespace" if !matches(&NAMESPACE, value) => {
            Err("Use um namespace válido do C#, como Loja.Api.".to_owned())
        }
        "TargetFramework" | "TargetFrameworks" => {
            match value.split(';').map(str::trim).find(|f| !f.is_empty() && !matches(&FRAMEWORK, f))
            {
                Some(wrong) => {
                    Err(format!("{wrong} não é uma estrutura válida. Use, por exemplo, net10.0."))
                }
                None => Ok(()),
            }
        }
        "WarningLevel" if value.parse::<u16>().is_err() => {
            Err("Use um número de 0 a 9999.".to_owned())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_properties_and_names_are_unique() {
        for page in Page::ALL {
            assert!(!sections(page).is_empty(), "{page:?}");
        }
        for (i, spec) in CATALOG.iter().enumerate() {
            assert!(CATALOG[i + 1..].iter().all(|other| other.name != spec.name), "{}", spec.name);
        }
        assert_eq!(
            sections(Page::Build),
            ["Geral", "Erros e avisos", "Saída", "Eventos", "Publicar", "Avançado"]
        );
        assert!(spec("nullable").is_some_and(|s| !s.per_config));
        assert!(spec("DefineConstants").is_some_and(|s| s.per_config));
        assert!(!evaluated_names().contains(&"PreBuild"));
    }

    #[test]
    fn validates_version_namespace_and_framework() {
        assert!(validate("Version", "1.2.3-beta.1").is_ok());
        assert!(validate("Version", "1.2").is_ok());
        assert!(validate("Version", "um").is_err());
        assert!(validate("Version", "$(Base).1").is_ok());
        assert!(validate("RootNamespace", "Loja.Api").is_ok());
        assert!(validate("RootNamespace", "Loja..Api").is_err());
        assert!(validate("RootNamespace", "1Loja").is_err());
        assert!(validate("TargetFramework", "net10.0").is_ok());
        assert!(validate("TargetFramework", "net10.0-windows10.0.19041.0").is_ok());
        assert!(validate("TargetFrameworks", "net10.0;netstandard2.0").is_ok());
        assert_eq!(
            validate("TargetFrameworks", "net10.0;dez").unwrap_err(),
            "dez não é uma estrutura válida. Use, por exemplo, net10.0."
        );
        assert!(validate("WarningLevel", "x").is_err());
        assert!(validate("Nullable", "").is_ok());
    }
}
