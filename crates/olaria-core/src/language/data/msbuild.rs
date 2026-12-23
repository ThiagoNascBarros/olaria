//! What a project file (`.csproj`, `.props`, `.targets`) completes: MSBuild elements,
//! the common properties with a description, attributes and known values.

use super::{Suggestion, SuggestionKind, xml::XmlPlace};

/// Elements that go directly in `<Project>`.
const PROJECT: &[(&str, &str)] = &[
    ("PropertyGroup", "Grupo de propriedades do projeto."),
    ("ItemGroup", "Grupo de itens: arquivos, pacotes e referências."),
    ("Target", "Conjunto de tarefas que o MSBuild executa."),
    ("Import", "Importa outro arquivo de projeto."),
    ("ItemDefinitionGroup", "Metadados padrão para os itens."),
    ("Choose", "Escolhe grupos de propriedades e itens por condição."),
    ("Sdk", "SDK usado pelo projeto."),
];

/// Items of `<ItemGroup>`.
const ITEMS: &[(&str, &str)] = &[
    ("PackageReference", "Referência a um pacote NuGet."),
    ("ProjectReference", "Referência a outro projeto."),
    ("Reference", "Referência a um assembly."),
    (
        "FrameworkReference",
        "Referência a um framework compartilhado, como Microsoft.AspNetCore.App.",
    ),
    ("Compile", "Arquivo de código compilado."),
    ("Content", "Arquivo copiado com a saída ou publicado."),
    ("None", "Arquivo que não entra na compilação."),
    ("EmbeddedResource", "Arquivo embutido no assembly."),
    ("Folder", "Pasta vazia mostrada no projeto."),
    ("Using", "using global gerado para o projeto."),
    ("InternalsVisibleTo", "Deixa outro assembly ver os membros internal."),
    ("PackageVersion", "Versão central de um pacote (Directory.Packages.props)."),
];

/// Tasks of `<Target>`.
const TASKS: &[(&str, &str)] = &[
    ("Message", "Escreve uma mensagem na saída do build."),
    ("Exec", "Executa um comando."),
    ("Copy", "Copia arquivos."),
    ("Delete", "Apaga arquivos."),
    ("MakeDir", "Cria pastas."),
    ("RemoveDir", "Apaga pastas."),
    ("Error", "Para o build com um erro."),
    ("Warning", "Mostra um aviso."),
    ("CallTarget", "Executa outro target."),
    ("MSBuild", "Executa targets de outros projetos."),
    ("WriteLinesToFile", "Escreve linhas num arquivo."),
];

/// Common properties of `<PropertyGroup>`, with the values they take.
const PROPERTIES: &[(&str, &str, &[&str])] = &[
    (
        "TargetFramework",
        "Framework de destino, como net10.0.",
        &["net10.0", "net9.0", "net8.0", "netstandard2.1", "netstandard2.0"],
    ),
    ("TargetFrameworks", "Vários frameworks de destino, separados por ponto e vírgula.", &[]),
    ("OutputType", "Tipo de saída: executável ou biblioteca.", &["Exe", "Library", "WinExe"]),
    (
        "Nullable",
        "Contexto de tipos de referência anuláveis.",
        &["enable", "disable", "warnings", "annotations"],
    ),
    ("ImplicitUsings", "Gera os usings globais comuns do SDK.", &["enable", "disable"]),
    ("LangVersion", "Versão da linguagem C#.", &["latest", "preview", "default", "14", "13", "12"]),
    ("RootNamespace", "Namespace raiz dos arquivos novos.", &[]),
    ("AssemblyName", "Nome do assembly gerado.", &[]),
    ("Version", "Versão do pacote e do assembly.", &[]),
    ("Authors", "Autores do pacote.", &[]),
    ("Description", "Descrição do pacote.", &[]),
    ("PackageId", "Identificador do pacote NuGet.", &[]),
    ("PackageLicenseExpression", "Licença do pacote, como MIT.", &["MIT", "Apache-2.0"]),
    ("TreatWarningsAsErrors", "Trata avisos como erros.", &["true", "false"]),
    ("WarningsAsErrors", "Avisos tratados como erros.", &[]),
    ("NoWarn", "Avisos ignorados, separados por ponto e vírgula.", &[]),
    ("GenerateDocumentationFile", "Gera o XML de documentação.", &["true", "false"]),
    ("IsPackable", "Se o projeto gera pacote NuGet.", &["true", "false"]),
    ("IsTestProject", "Marca o projeto como de testes.", &["true", "false"]),
    ("InvariantGlobalization", "Usa a cultura invariável.", &["true", "false"]),
    ("PublishAot", "Publica com AOT nativo.", &["true", "false"]),
    ("PublishSingleFile", "Publica num arquivo só.", &["true", "false"]),
    ("SelfContained", "Inclui o runtime na publicação.", &["true", "false"]),
    (
        "RuntimeIdentifier",
        "Plataforma de destino, como linux-x64.",
        &["linux-x64", "linux-arm64", "win-x64", "osx-arm64"],
    ),
    ("Configuration", "Configuração do build.", &["Debug", "Release"]),
    ("Optimize", "Otimiza o código gerado.", &["true", "false"]),
    ("DebugType", "Tipo de símbolos de depuração.", &["portable", "embedded", "full", "none"]),
    ("UserSecretsId", "Identificador dos segredos do usuário.", &[]),
    ("EnableDefaultCompileItems", "Inclui os .cs da pasta sozinho.", &["true", "false"]),
    (
        "ManagePackageVersionsCentrally",
        "Versões de pacotes no Directory.Packages.props.",
        &["true", "false"],
    ),
    (
        "AnalysisLevel",
        "Nível dos analisadores de código.",
        &["latest", "latest-recommended", "latest-all"],
    ),
    ("EnforceCodeStyleInBuild", "Aplica o estilo de código no build.", &["true", "false"]),
    ("Deterministic", "Build determinístico.", &["true", "false"]),
    ("BaseOutputPath", "Pasta base da saída.", &[]),
    ("OutputPath", "Pasta da saída.", &[]),
];

/// Attributes by element.
fn attributes(element: &str) -> &'static [(&'static str, &'static str)] {
    match element {
        "Project" => &[
            ("Sdk", "SDK do projeto, como Microsoft.NET.Sdk."),
            ("DefaultTargets", "Targets executados por padrão."),
        ],
        "Import" => &[
            ("Project", "Arquivo importado."),
            ("Sdk", "SDK do arquivo importado."),
            ("Condition", "Condição para importar."),
        ],
        "Target" => &[
            ("Name", "Nome do target."),
            ("BeforeTargets", "Executa antes destes targets."),
            ("AfterTargets", "Executa depois destes targets."),
            ("DependsOnTargets", "Targets executados antes deste."),
            ("Condition", "Condição para executar."),
        ],
        "PackageReference" => &[
            ("Include", "Nome do pacote."),
            ("Version", "Versão do pacote."),
            ("PrivateAssets", "Partes do pacote que não passam adiante."),
            ("IncludeAssets", "Partes do pacote usadas."),
            ("ExcludeAssets", "Partes do pacote ignoradas."),
            ("Condition", "Condição para usar o pacote."),
        ],
        "PropertyGroup" | "ItemGroup" => &[
            ("Condition", "Condição para valer, como '$(Configuration)' == 'Debug'."),
            ("Label", "Rótulo do grupo."),
        ],
        "Exec" => &[
            ("Command", "Comando executado."),
            ("WorkingDirectory", "Pasta onde roda."),
            ("Condition", "Condição para executar."),
        ],
        "Message" => {
            &[("Text", "Texto da mensagem."), ("Importance", "Importância: high, normal ou low.")]
        }
        _ if ITEMS.iter().any(|(name, _)| *name == element) => &[
            ("Include", "Arquivos ou nome incluídos."),
            ("Update", "Altera itens já incluídos."),
            ("Remove", "Remove itens."),
            ("Exclude", "Arquivos excluídos do Include."),
            ("Condition", "Condição para valer."),
        ],
        _ => &[("Condition", "Condição para valer.")],
    }
}

fn attribute_values(element: &str, attribute: &str) -> &'static [&'static str] {
    match (element, attribute) {
        ("Project", "Sdk") => &[
            "Microsoft.NET.Sdk",
            "Microsoft.NET.Sdk.Web",
            "Microsoft.NET.Sdk.Worker",
            "Microsoft.NET.Sdk.Razor",
            "Microsoft.NET.Sdk.BlazorWebAssembly",
        ],
        ("PackageReference", "PrivateAssets" | "IncludeAssets" | "ExcludeAssets") => {
            &["all", "none", "runtime", "build", "analyzers", "compile", "contentfiles", "native"]
        }
        ("Message", "Importance") => &["high", "normal", "low"],
        ("FrameworkReference", "Include") => {
            &["Microsoft.AspNetCore.App", "Microsoft.WindowsDesktop.App"]
        }
        _ => &[],
    }
}

fn suggestion(
    label: &str,
    insert: String,
    kind: SuggestionKind,
    documentation: &str,
) -> Suggestion {
    Suggestion {
        label: label.to_owned(),
        insert,
        kind,
        detail: None,
        documentation: (!documentation.is_empty()).then(|| documentation.to_owned()),
    }
}

/// The completions for `place`. `frameworks` are the installed target frameworks, offered first.
pub fn complete(place: &XmlPlace, frameworks: &[String]) -> Vec<Suggestion> {
    let elements = |list: &[(&str, &str)]| {
        list.iter()
            .map(|(name, about)| {
                suggestion(name, (*name).to_owned(), SuggestionKind::Element, about)
            })
            .collect()
    };
    match place {
        XmlPlace::Element { parent: None } => {
            elements(&[("Project", "Raiz do arquivo de projeto.")])
        }
        XmlPlace::Element { parent: Some(parent) } => match parent.as_str() {
            "Project" => elements(PROJECT),
            "ItemGroup" => elements(ITEMS),
            "Target" => elements(TASKS),
            "PropertyGroup" => PROPERTIES
                .iter()
                .map(|(name, about, _)| {
                    suggestion(name, (*name).to_owned(), SuggestionKind::Property, about)
                })
                .collect(),
            _ => Vec::new(),
        },
        XmlPlace::Attribute { element, existing } => attributes(element)
            .iter()
            .filter(|(name, _)| !existing.iter().any(|done| done == name))
            .map(|(name, about)| {
                suggestion(name, format!("{name}=\"\""), SuggestionKind::Attribute, about)
            })
            .collect(),
        XmlPlace::AttributeValue { element, attribute } => attribute_values(element, attribute)
            .iter()
            .map(|value| suggestion(value, (*value).to_owned(), SuggestionKind::Value, ""))
            .collect(),
        XmlPlace::Text { element, parent } if parent.as_deref() == Some("PropertyGroup") => {
            let Some((_, _, values)) = PROPERTIES.iter().find(|(name, ..)| name == element) else {
                return Vec::new();
            };
            let mut items: Vec<Suggestion> = Vec::new();
            if element == "TargetFramework" {
                for framework in frameworks {
                    items.push(suggestion(
                        framework,
                        framework.clone(),
                        SuggestionKind::Value,
                        "Instalado",
                    ));
                }
            }
            for value in values.iter() {
                if !items.iter().any(|item| item.label == *value) {
                    items.push(suggestion(value, (*value).to_owned(), SuggestionKind::Value, ""));
                }
            }
            items
        }
        XmlPlace::Text { .. } => Vec::new(),
    }
}

/// The description of an element or property, for the hint.
pub fn describe(name: &str) -> Option<&'static str> {
    PROPERTIES
        .iter()
        .map(|(property, about, _)| (*property, *about))
        .chain(PROJECT.iter().copied())
        .chain(ITEMS.iter().copied())
        .chain(TASKS.iter().copied())
        .find(|(element, _)| *element == name)
        .map(|(_, about)| about)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::data::xml::place_at;

    fn labels(text: &str) -> Vec<String> {
        let (place, _) = place_at(text, text.len()).unwrap();
        complete(&place, &["net10.0".into()]).into_iter().map(|item| item.label).collect()
    }

    #[test]
    fn completes_elements_properties_attributes_and_values() {
        assert!(labels("<Project>\n  <").contains(&"PropertyGroup".to_owned()));
        assert!(labels("<Project><ItemGroup><Pack").contains(&"PackageReference".to_owned()));
        let properties = labels("<Project><PropertyGroup><Nu");
        assert!(properties.contains(&"Nullable".to_owned()));
        assert_eq!(
            labels("<Project><PropertyGroup><Nullable>"),
            ["enable", "disable", "warnings", "annotations"]
        );
        assert_eq!(labels("<Project><PropertyGroup><TargetFramework>")[0], "net10.0");
        assert_eq!(
            labels("<Project><ItemGroup><PackageReference Include=\"A\" "),
            ["Version", "PrivateAssets", "IncludeAssets", "ExcludeAssets", "Condition"]
        );
        assert!(labels("<Project Sdk=\"").contains(&"Microsoft.NET.Sdk.Web".to_owned()));
        assert_eq!(describe("Nullable"), Some("Contexto de tipos de referência anuláveis."));
    }
}
