//! The models of "Adicionar novo item", by category.

use std::{fs, path::Path};

use crate::dotnet::msbuild::ProjectTraits;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Code,
    Data,
    Web,
    Test,
    Config,
}

impl Category {
    pub const ALL: [Self; 5] = [Self::Code, Self::Data, Self::Web, Self::Test, Self::Config];

    pub fn label(self) -> &'static str {
        match self {
            Self::Code => "Código",
            Self::Data => "Dados",
            Self::Web => "Web",
            Self::Test => "Teste",
            Self::Config => "Geral",
        }
    }
}

/// Nodes of the template tree, as in the "Add New Item" of Visual Studio: a node lists the
/// models of every node below it.
const GROUPS: [&str; 9] = [
    "C#",
    "C#/Código",
    "C#/Dados",
    "C#/Geral",
    "C#/Teste",
    "C#/Web",
    "C#/ASP.NET Core",
    "C#/ASP.NET Core/Código",
    "C#/ASP.NET Core/Web",
];

/// The nodes that have models among `templates`, parents before children.
pub fn groups(templates: &[&ItemTemplate]) -> Vec<&'static str> {
    let used = |group: &&str| {
        let below = format!("{group}/");
        templates.iter().any(|t| t.group() == *group || t.group().starts_with(&below))
    };
    GROUPS.into_iter().filter(used).collect()
}

/// `group` is the node or one of its ancestors.
pub fn in_group(template: &ItemTemplate, group: &str) -> bool {
    let own = template.group();
    own == group || own.strip_prefix(group).is_some_and(|rest| rest.starts_with('/'))
}

/// Which projects offer the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requirement {
    Any,
    Web,
    Test,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TemplateId {
    Class,
    Interface,
    Enum,
    Record,
    Struct,
    StaticClass,
    EmptyCode,
    Resources,
    Json,
    Xml,
    Text,
    AppSettings,
    RazorComponent,
    RazorPage,
    ApiController,
    MvcController,
    MvcView,
    Html,
    Css,
    JavaScript,
    Http,
    TestClass,
    EditorConfig,
    GitIgnore,
    GlobalJson,
    NugetConfig,
    BuildProps,
    BuildTargets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemTemplate {
    pub id: TemplateId,
    pub category: Category,
    pub label: &'static str,
    /// Suggested name without the extension: `Class` gives `Class1.cs`, `Class2.cs`…
    pub default_name: &'static str,
    /// Extension of the main file, dot included. Fixed names keep it whole (`.gitignore`).
    pub extension: &'static str,
    /// The name is always the same (`appsettings.json`); a number goes in only on a clash.
    pub fixed_name: bool,
    pub needs: Requirement,
}

const fn model(
    id: TemplateId,
    category: Category,
    label: &'static str,
    default_name: &'static str,
    extension: &'static str,
) -> ItemTemplate {
    ItemTemplate {
        id,
        category,
        label,
        default_name,
        extension,
        fixed_name: false,
        needs: Requirement::Any,
    }
}

const fn fixed(model: ItemTemplate) -> ItemTemplate {
    ItemTemplate { fixed_name: true, ..model }
}

const fn needs(model: ItemTemplate, needs: Requirement) -> ItemTemplate {
    ItemTemplate { needs, ..model }
}

use Category::*;
use TemplateId as Id;

static CATALOG: [ItemTemplate; 28] = [
    model(Id::Class, Code, "Classe", "Class", ".cs"),
    model(Id::Interface, Code, "Interface", "Interface", ".cs"),
    model(Id::Enum, Code, "Enumeração", "Enum", ".cs"),
    model(Id::Record, Code, "Record", "Record", ".cs"),
    model(Id::Struct, Code, "Struct", "Struct", ".cs"),
    model(Id::StaticClass, Code, "Classe estática", "Class", ".cs"),
    model(Id::EmptyCode, Code, "Arquivo de código", "CodeFile", ".cs"),
    model(Id::Resources, Data, "Arquivo de recursos", "Resource", ".resx"),
    model(Id::Json, Data, "Arquivo JSON", "JsonFile", ".json"),
    model(Id::Xml, Data, "Arquivo XML", "XmlFile", ".xml"),
    model(Id::Text, Data, "Arquivo de texto", "TextFile", ".txt"),
    fixed(model(Id::AppSettings, Data, "Configurações do app", "appsettings", ".json")),
    needs(
        model(Id::RazorComponent, Web, "Componente Razor", "Component", ".razor"),
        Requirement::Web,
    ),
    needs(model(Id::RazorPage, Web, "Página Razor", "Page", ".cshtml"), Requirement::Web),
    needs(
        fixed(model(Id::ApiController, Web, "Controlador de API", "ValuesController", ".cs")),
        Requirement::Web,
    ),
    needs(
        fixed(model(Id::MvcController, Web, "Controlador MVC", "HomeController", ".cs")),
        Requirement::Web,
    ),
    needs(fixed(model(Id::MvcView, Web, "Exibição MVC", "Index", ".cshtml")), Requirement::Web),
    model(Id::Html, Web, "Página HTML", "HtmlPage", ".html"),
    model(Id::Css, Web, "Folha de estilos", "StyleSheet", ".css"),
    model(Id::JavaScript, Web, "Arquivo JavaScript", "JavaScript", ".js"),
    model(Id::Http, Web, "Requisições HTTP", "Requests", ".http"),
    needs(model(Id::TestClass, Test, "Classe de teste", "UnitTest", ".cs"), Requirement::Test),
    fixed(model(Id::EditorConfig, Config, "EditorConfig", "", ".editorconfig")),
    fixed(model(Id::GitIgnore, Config, "Git ignore", "", ".gitignore")),
    fixed(model(Id::GlobalJson, Config, "global.json", "global", ".json")),
    fixed(model(Id::NugetConfig, Config, "NuGet.config", "nuget", ".config")),
    fixed(model(Id::BuildProps, Config, "Directory.Build.props", "Directory.Build", ".props")),
    fixed(model(
        Id::BuildTargets,
        Config,
        "Directory.Build.targets",
        "Directory.Build",
        ".targets",
    )),
];

impl ItemTemplate {
    /// Node of the tree where the model is, such as `C#/ASP.NET Core/Web`.
    pub fn group(&self) -> &'static str {
        match (self.category, self.needs) {
            (Category::Web, Requirement::Web) if self.extension == ".cs" => {
                "C#/ASP.NET Core/Código"
            }
            (Category::Web, Requirement::Web) => "C#/ASP.NET Core/Web",
            (Category::Code, _) => "C#/Código",
            (Category::Data, _) => "C#/Dados",
            (Category::Web, _) => "C#/Web",
            (Category::Test, _) => "C#/Teste",
            (Category::Config, _) => "C#/Geral",
        }
    }

    /// What the model creates, for the side panel.
    pub fn description(&self) -> &'static str {
        match self.id {
            Id::Class => "Uma definição de classe vazia.",
            Id::Interface => "Uma definição de interface vazia.",
            Id::Enum => "Uma enumeração vazia.",
            Id::Record => "Um record vazio, com igualdade por valor.",
            Id::Struct => "Uma struct vazia.",
            Id::StaticClass => "Uma classe estática vazia, para métodos utilitários.",
            Id::EmptyCode => "Um arquivo de código C# vazio.",
            Id::Resources => "Um arquivo para textos e outros recursos do projeto.",
            Id::Json => "Um arquivo JSON vazio.",
            Id::Xml => "Um arquivo XML vazio.",
            Id::Text => "Um arquivo de texto vazio.",
            Id::AppSettings => "As configurações do aplicativo, lidas na inicialização.",
            Id::RazorComponent => "Um componente Razor do Blazor.",
            Id::RazorPage => "Uma Razor Page com o seu modelo de página.",
            Id::ApiController => "Um controlador de API com o roteamento por atributo.",
            Id::MvcController => "Um controlador MVC com a ação Index.",
            Id::MvcView => "Uma exibição Razor do MVC.",
            Id::Html => "Uma página HTML.",
            Id::Css => "Uma folha de estilos CSS.",
            Id::JavaScript => "Um arquivo JavaScript.",
            Id::Http => "Requisições HTTP para testar a API pelo editor.",
            Id::TestClass => "Uma classe de testes da biblioteca de testes do projeto.",
            Id::EditorConfig => "Regras de estilo e formatação do código.",
            Id::GitIgnore => "Os arquivos que o Git deve ignorar.",
            Id::GlobalJson => "Fixa a versão do SDK do .NET usada na pasta.",
            Id::NugetConfig => "As fontes de pacotes NuGet.",
            Id::BuildProps => "Propriedades do MSBuild comuns aos projetos da pasta.",
            Id::BuildTargets => "Destinos do MSBuild comuns aos projetos da pasta.",
        }
    }
}

/// Every model, in the order the dialog shows them.
pub fn catalog() -> &'static [ItemTemplate] {
    &CATALOG
}

pub fn template(id: TemplateId) -> &'static ItemTemplate {
    CATALOG.iter().find(|template| template.id == id).unwrap_or(&CATALOG[0])
}

/// The models a project offers: Web only in web projects, Test only in test projects.
pub fn available(traits: &ProjectTraits) -> Vec<&'static ItemTemplate> {
    let offers = |template: &&ItemTemplate| match template.needs {
        Requirement::Any => true,
        Requirement::Web => traits.is_web,
        Requirement::Test => traits.is_test,
    };
    CATALOG.iter().filter(offers).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TestFramework {
    #[default]
    XUnit,
    NUnit,
    MsTest,
}

/// Test library the project references; xUnit when none is found.
pub fn test_framework(csproj: &Path) -> TestFramework {
    let text = fs::read_to_string(csproj).unwrap_or_default().to_lowercase();
    if text.contains("\"nunit\"") || text.contains("include=\"nunit") {
        TestFramework::NUnit
    } else if text.contains("mstest") {
        TestFramework::MsTest
    } else {
        TestFramework::XUnit
    }
}

/// File name a model suggests in `folder`: `Class1.cs`, `Class2.cs`… without clashing.
pub fn suggest_name(template: &ItemTemplate, folder: &Path) -> String {
    let name = |number: Option<usize>| {
        let number = number.map(|number| number.to_string()).unwrap_or_default();
        format!("{}{number}{}", template.default_name, template.extension)
    };
    if template.fixed_name && !folder.join(name(None)).exists() {
        return name(None);
    }
    let first = if template.fixed_name { 2 } else { 1 };
    (first..)
        .map(|number| name(Some(number)))
        .find(|name| !taken(template, folder, name))
        .unwrap_or_default()
}

/// A Razor page also takes its `.cshtml.cs`.
fn taken(template: &ItemTemplate, folder: &Path, name: &str) -> bool {
    folder.join(name).exists()
        || (template.id == TemplateId::RazorPage && folder.join(format!("{name}.cs")).exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_and_test_models_depend_on_the_project() {
        let ids = |traits| available(&traits).iter().map(|t| t.id).collect::<Vec<_>>();
        let plain = ids(ProjectTraits::default());
        assert!(plain.contains(&Id::Class) && plain.contains(&Id::Html));
        assert!(!plain.contains(&Id::RazorPage) && !plain.contains(&Id::TestClass));
        let web = ids(ProjectTraits { is_web: true, ..Default::default() });
        assert!(web.contains(&Id::RazorPage) && !web.contains(&Id::TestClass));
        let test = ids(ProjectTraits { is_test: true, ..Default::default() });
        assert!(test.contains(&Id::TestClass) && !test.contains(&Id::ApiController));
    }

    #[test]
    fn every_category_has_models() {
        for category in Category::ALL {
            assert!(catalog().iter().any(|t| t.category == category), "{category:?}");
        }
        assert_eq!(catalog().len(), 28);
    }

    #[test]
    fn suggested_name_counts_up_without_clashing() {
        let dir = tempfile::tempdir().unwrap();
        let class = template(Id::Class);
        assert_eq!(suggest_name(class, dir.path()), "Class1.cs");
        fs::write(dir.path().join("Class1.cs"), "").unwrap();
        assert_eq!(suggest_name(class, dir.path()), "Class2.cs");
        assert_eq!(suggest_name(template(Id::Interface), dir.path()), "Interface1.cs");
    }

    #[test]
    fn fixed_names_get_a_number_only_on_a_clash() {
        let dir = tempfile::tempdir().unwrap();
        let settings = template(Id::AppSettings);
        assert_eq!(suggest_name(settings, dir.path()), "appsettings.json");
        fs::write(dir.path().join("appsettings.json"), "").unwrap();
        assert_eq!(suggest_name(settings, dir.path()), "appsettings2.json");
        assert_eq!(suggest_name(template(Id::GitIgnore), dir.path()), ".gitignore");
    }

    #[test]
    fn razor_page_counts_its_code_behind() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Page1.cshtml.cs"), "").unwrap();
        assert_eq!(suggest_name(template(Id::RazorPage), dir.path()), "Page2.cshtml");
    }

    #[test]
    fn test_library_comes_from_the_packages() {
        let dir = tempfile::tempdir().unwrap();
        let project = |name: &str, package: &str| {
            let file = dir.path().join(name);
            let body = format!(
                "<Project><ItemGroup><PackageReference Include=\"{package}\" /></ItemGroup></Project>"
            );
            fs::write(&file, body).unwrap();
            test_framework(&file)
        };
        assert_eq!(project("a.csproj", "xunit.v3"), TestFramework::XUnit);
        assert_eq!(project("b.csproj", "NUnit"), TestFramework::NUnit);
        assert_eq!(project("c.csproj", "MSTest"), TestFramework::MsTest);
    }
}
