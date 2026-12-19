//! Text of each model. Written with four spaces and `\n`; [`render`] applies the project's style.

use super::catalog::{ItemTemplate, TemplateId, TestFramework};

/// What the text of a model depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderContext {
    pub namespace: String,
    /// Valid C# identifier made from the file name.
    pub type_name: String,
    /// Name of the main file, extension included.
    pub file_name: String,
    /// `namespace X;` instead of `namespace X { }`.
    pub file_scoped: bool,
    /// One level of indentation: spaces or a tab.
    pub indent: String,
    pub newline: &'static str,
    pub test_framework: TestFramework,
    /// SDK that `global.json` pins.
    pub sdk_version: String,
}

impl Default for RenderContext {
    fn default() -> Self {
        Self {
            namespace: "Projeto".into(),
            type_name: "Class1".into(),
            file_name: "Class1.cs".into(),
            file_scoped: true,
            indent: "    ".into(),
            newline: "\n",
            test_framework: TestFramework::XUnit,
            sdk_version: "10.0.100".into(),
        }
    }
}

/// Files of a model: name and text. Only the Razor page has two.
pub fn render(template: &ItemTemplate, ctx: &RenderContext) -> Vec<(String, String)> {
    let name = &ctx.type_name;
    let main = |text: String| vec![(ctx.file_name.clone(), finish(&text, ctx))];
    match template.id {
        TemplateId::Class => main(csharp(ctx, &[], &format!("internal class {name}\n{{\n}}"))),
        TemplateId::Interface => {
            main(csharp(ctx, &[], &format!("internal interface {name}\n{{\n}}")))
        }
        TemplateId::Enum => main(csharp(ctx, &[], &format!("internal enum {name}\n{{\n}}"))),
        TemplateId::Record => main(csharp(ctx, &[], &format!("internal record {name}\n{{\n}}"))),
        TemplateId::Struct => main(csharp(ctx, &[], &format!("internal struct {name}\n{{\n}}"))),
        TemplateId::StaticClass => {
            main(csharp(ctx, &[], &format!("internal static class {name}\n{{\n}}")))
        }
        TemplateId::EmptyCode | TemplateId::Text | TemplateId::Css | TemplateId::JavaScript => {
            main(String::new())
        }
        TemplateId::Resources => main(RESX.into()),
        TemplateId::Json => main("{\n}\n".into()),
        TemplateId::Xml => {
            main("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<root>\n</root>\n".into())
        }
        TemplateId::AppSettings => main(APPSETTINGS.into()),
        TemplateId::RazorComponent => main(format!("<h3>{name}</h3>\n\n@code {{\n\n}}\n")),
        TemplateId::RazorPage => razor_page(ctx),
        TemplateId::ApiController => main(csharp(
            ctx,
            &["Microsoft.AspNetCore.Mvc"],
            &format!(
                "[Route(\"api/[controller]\")]\n[ApiController]\npublic class {name} : ControllerBase\n{{\n}}"
            ),
        )),
        TemplateId::MvcController => main(csharp(
            ctx,
            &["Microsoft.AspNetCore.Mvc"],
            &format!(
                "public class {name} : Controller\n{{\n    public IActionResult Index()\n    {{\n        return View();\n    }}\n}}"
            ),
        )),
        TemplateId::MvcView => {
            main(format!("@{{\n    ViewData[\"Title\"] = \"{name}\";\n}}\n\n<h1>{name}</h1>\n"))
        }
        TemplateId::Html => main(format!(
            "<!DOCTYPE html>\n<html lang=\"pt-BR\">\n<head>\n    <meta charset=\"utf-8\" />\n    <title>{name}</title>\n</head>\n<body>\n\n</body>\n</html>\n"
        )),
        TemplateId::Http => main(
            "@host = http://localhost:5000\n\nGET {{host}}/\nAccept: application/json\n\n###\n"
                .into(),
        ),
        TemplateId::TestClass => main(test_class(ctx)),
        TemplateId::EditorConfig => main(EDITORCONFIG.into()),
        TemplateId::GitIgnore => main(GITIGNORE.into()),
        TemplateId::GlobalJson => main(format!(
            "{{\n    \"sdk\": {{\n        \"version\": \"{}\"\n    }}\n}}\n",
            ctx.sdk_version
        )),
        TemplateId::NugetConfig => main(NUGET_CONFIG.into()),
        TemplateId::BuildProps => {
            main("<Project>\n    <PropertyGroup>\n    </PropertyGroup>\n</Project>\n".into())
        }
        TemplateId::BuildTargets => main("<Project>\n</Project>\n".into()),
    }
}

/// Usings, the namespace and the body, file or block scoped.
fn csharp(ctx: &RenderContext, usings: &[&str], body: &str) -> String {
    let mut text: String = usings.iter().map(|using| format!("using {using};\n")).collect();
    if !usings.is_empty() {
        text.push('\n');
    }
    let namespace = &ctx.namespace;
    if ctx.file_scoped {
        text += &format!("namespace {namespace};\n\n{body}\n");
    } else {
        let indented: Vec<String> = body
            .lines()
            .map(|line| match line.is_empty() {
                true => String::new(),
                false => format!("    {line}"),
            })
            .collect();
        text += &format!("namespace {namespace}\n{{\n{}\n}}\n", indented.join("\n"));
    }
    text
}

fn razor_page(ctx: &RenderContext) -> Vec<(String, String)> {
    let name = &ctx.type_name;
    let page = format!("@page\n@model {}.{name}Model\n@{{\n}}\n", ctx.namespace);
    let code = csharp(
        ctx,
        &["Microsoft.AspNetCore.Mvc", "Microsoft.AspNetCore.Mvc.RazorPages"],
        &format!(
            "public class {name}Model : PageModel\n{{\n    public void OnGet()\n    {{\n    }}\n}}"
        ),
    );
    vec![
        (ctx.file_name.clone(), finish(&page, ctx)),
        (format!("{}.cs", ctx.file_name), finish(&code, ctx)),
    ]
}

fn test_class(ctx: &RenderContext) -> String {
    let name = &ctx.type_name;
    let (using, class_attribute, method_attribute, body) = match ctx.test_framework {
        TestFramework::XUnit => ("Xunit", "", "[Fact]", ""),
        TestFramework::NUnit => {
            ("NUnit.Framework", "[TestFixture]\n", "[Test]", "        Assert.Pass();\n")
        }
        TestFramework::MsTest => {
            ("Microsoft.VisualStudio.TestTools.UnitTesting", "[TestClass]\n", "[TestMethod]", "")
        }
    };
    csharp(
        ctx,
        &[using],
        &format!(
            "{class_attribute}public class {name}\n{{\n    {method_attribute}\n    public void Test1()\n    {{\n{body}    }}\n}}"
        ),
    )
}

/// Swaps the four spaces of each level for the project's indentation, and `\n` for its newline.
fn finish(text: &str, ctx: &RenderContext) -> String {
    let lines = text.split('\n').map(|line| {
        let content = line.trim_start_matches(' ');
        let levels = (line.len() - content.len()) / 4;
        let rest = &line[levels * 4..];
        format!("{}{rest}", ctx.indent.repeat(levels))
    });
    lines.collect::<Vec<_>>().join(ctx.newline)
}

const RESX: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<root>
    <resheader name="resmimetype">
        <value>text/microsoft-resx</value>
    </resheader>
    <resheader name="version">
        <value>2.0</value>
    </resheader>
    <resheader name="reader">
        <value>System.Resources.ResXResourceReader, System.Windows.Forms, Version=4.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089</value>
    </resheader>
    <resheader name="writer">
        <value>System.Resources.ResXResourceWriter, System.Windows.Forms, Version=4.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089</value>
    </resheader>
</root>
"#;

const APPSETTINGS: &str = r#"{
    "Logging": {
        "LogLevel": {
            "Default": "Information",
            "Microsoft.AspNetCore": "Warning"
        }
    }
}
"#;

const NUGET_CONFIG: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<configuration>
    <packageSources>
        <!--To inherit the global NuGet package sources remove the <clear/> line below -->
        <clear />
        <add key="nuget" value="https://api.nuget.org/v3/index.json" />
    </packageSources>
</configuration>
"#;

const EDITORCONFIG: &str = r#"root = true

# All files
[*]
indent_style = space

# Xml files
[*.xml]
indent_size = 2

# C# files
[*.cs]
indent_size = 4
tab_width = 4
insert_final_newline = true
csharp_style_namespace_declarations = file_scoped:suggestion
dotnet_sort_system_directives_first = true
"#;

const GITIGNORE: &str = r#"## .NET: build output, user files and tools.
[Dd]ebug/
[Rr]elease/
x64/
x86/
[Bb]in/
[Oo]bj/
[Ll]og/
[Ll]ogs/
.vs/
.vscode/
.idea/
*.user
*.suo
*.userprefs
*.rsuser
*.swp
TestResults/
[Tt]est[Rr]esult*/
*.trx
coverage*.json
coverage*.xml
*.nupkg
*.snupkg
**/[Pp]ackages/*
!**/[Pp]ackages/build/
project.lock.json
artifacts/
publish/
*.log
.DS_Store
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dotnet::items::catalog::template;

    fn named(name: &str) -> RenderContext {
        RenderContext {
            namespace: "Loja.Modelos".into(),
            type_name: name.into(),
            file_name: format!("{name}.cs"),
            ..Default::default()
        }
    }

    fn text(id: TemplateId, ctx: &RenderContext) -> String {
        render(template(id), ctx).remove(0).1
    }

    #[test]
    fn class_uses_a_file_scoped_namespace() {
        assert_eq!(
            text(TemplateId::Class, &named("Pedido")),
            "namespace Loja.Modelos;\n\ninternal class Pedido\n{\n}\n"
        );
    }

    #[test]
    fn block_scoped_namespace_indents_the_body() {
        let ctx = RenderContext { file_scoped: false, ..named("Pedido") };
        assert_eq!(
            text(TemplateId::Class, &ctx),
            "namespace Loja.Modelos\n{\n    internal class Pedido\n    {\n    }\n}\n"
        );
    }

    #[test]
    fn style_of_the_project_is_applied() {
        let ctx = RenderContext {
            file_scoped: false,
            indent: "\t".into(),
            newline: "\r\n",
            ..named("Pedido")
        };
        assert_eq!(
            text(TemplateId::Struct, &ctx),
            "namespace Loja.Modelos\r\n{\r\n\tinternal struct Pedido\r\n\t{\r\n\t}\r\n}\r\n"
        );
    }

    #[test]
    fn each_code_model_declares_its_type() {
        let ctx = named("Tipo");
        let cases = [
            (TemplateId::Interface, "internal interface Tipo\n{\n}"),
            (TemplateId::Enum, "internal enum Tipo\n{\n}"),
            (TemplateId::Record, "internal record Tipo\n{\n}"),
            (TemplateId::Struct, "internal struct Tipo\n{\n}"),
            (TemplateId::StaticClass, "internal static class Tipo\n{\n}"),
        ];
        for (id, body) in cases {
            assert_eq!(text(id, &ctx), format!("namespace Loja.Modelos;\n\n{body}\n"), "{id:?}");
        }
        assert_eq!(text(TemplateId::EmptyCode, &ctx), "");
    }

    #[test]
    fn resources_file_has_the_four_headers() {
        let resx = text(TemplateId::Resources, &named("Textos"));
        let document = roxmltree::Document::parse(&resx).unwrap();
        let headers: Vec<_> = document
            .descendants()
            .filter(|node| node.has_tag_name("resheader"))
            .filter_map(|node| node.attribute("name"))
            .collect();
        assert_eq!(headers, ["resmimetype", "version", "reader", "writer"]);
        assert!(!document.descendants().any(|node| node.has_tag_name("data")));
    }

    #[test]
    fn data_models() {
        let ctx = named("Dados");
        assert_eq!(text(TemplateId::Json, &ctx), "{\n}\n");
        assert!(roxmltree::Document::parse(&text(TemplateId::Xml, &ctx)).is_ok());
        assert_eq!(text(TemplateId::Text, &ctx), "");
        let settings: serde_json::Value =
            serde_json::from_str(&text(TemplateId::AppSettings, &ctx)).unwrap();
        assert_eq!(settings["Logging"]["LogLevel"]["Default"], "Information");
    }

    #[test]
    fn razor_page_has_two_files() {
        let ctx = RenderContext {
            namespace: "Loja.Pages".into(),
            type_name: "Contato".into(),
            file_name: "Contato.cshtml".into(),
            ..Default::default()
        };
        let files = render(template(TemplateId::RazorPage), &ctx);
        assert_eq!(
            files[0],
            ("Contato.cshtml".into(), "@page\n@model Loja.Pages.ContatoModel\n@{\n}\n".into())
        );
        assert_eq!(files[1].0, "Contato.cshtml.cs");
        assert_eq!(
            files[1].1,
            "using Microsoft.AspNetCore.Mvc;\nusing Microsoft.AspNetCore.Mvc.RazorPages;\n\n\
             namespace Loja.Pages;\n\npublic class ContatoModel : PageModel\n{\n    public void OnGet()\n    {\n    }\n}\n"
        );
    }

    #[test]
    fn web_models() {
        let ctx = named("PedidosController");
        assert_eq!(
            text(TemplateId::ApiController, &ctx),
            "using Microsoft.AspNetCore.Mvc;\n\nnamespace Loja.Modelos;\n\n[Route(\"api/[controller]\")]\n\
             [ApiController]\npublic class PedidosController : ControllerBase\n{\n}\n"
        );
        assert_eq!(
            text(TemplateId::MvcController, &ctx),
            "using Microsoft.AspNetCore.Mvc;\n\nnamespace Loja.Modelos;\n\npublic class PedidosController : Controller\n\
             {\n    public IActionResult Index()\n    {\n        return View();\n    }\n}\n"
        );
        let page = ctx.clone();
        assert_eq!(
            text(TemplateId::RazorComponent, &named("Contador")),
            "<h3>Contador</h3>\n\n@code {\n\n}\n"
        );
        assert_eq!(
            text(TemplateId::MvcView, &named("Index")),
            "@{\n    ViewData[\"Title\"] = \"Index\";\n}\n\n<h1>Index</h1>\n"
        );
        assert!(text(TemplateId::Html, &page).contains("<title>PedidosController</title>"));
        assert_eq!(text(TemplateId::Css, &page), "");
        assert_eq!(text(TemplateId::JavaScript, &page), "");
        assert!(text(TemplateId::Http, &page).starts_with("@host = http://localhost:5000\n"));
    }

    #[test]
    fn test_class_follows_the_library() {
        let mut ctx = named("PedidoTests");
        assert_eq!(
            text(TemplateId::TestClass, &ctx),
            "using Xunit;\n\nnamespace Loja.Modelos;\n\npublic class PedidoTests\n{\n    [Fact]\n    public void Test1()\n    {\n    }\n}\n"
        );
        ctx.test_framework = TestFramework::NUnit;
        assert_eq!(
            text(TemplateId::TestClass, &ctx),
            "using NUnit.Framework;\n\nnamespace Loja.Modelos;\n\n[TestFixture]\npublic class PedidoTests\n{\n    [Test]\n    public void Test1()\n    {\n        Assert.Pass();\n    }\n}\n"
        );
        ctx.test_framework = TestFramework::MsTest;
        let mstest = text(TemplateId::TestClass, &ctx);
        assert!(mstest.starts_with("using Microsoft.VisualStudio.TestTools.UnitTesting;\n"));
        assert!(
            mstest.contains("[TestClass]\npublic class PedidoTests")
                && mstest.contains("[TestMethod]")
        );
    }

    #[test]
    fn configuration_models() {
        let ctx = RenderContext { sdk_version: "10.0.116".into(), ..named("x") };
        let global: serde_json::Value =
            serde_json::from_str(&text(TemplateId::GlobalJson, &ctx)).unwrap();
        assert_eq!(global["sdk"]["version"], "10.0.116");
        assert!(roxmltree::Document::parse(&text(TemplateId::NugetConfig, &ctx)).is_ok());
        assert!(text(TemplateId::EditorConfig, &ctx).starts_with("root = true\n"));
        assert!(text(TemplateId::GitIgnore, &ctx).contains("[Bb]in/\n[Oo]bj/\n"));
        assert_eq!(
            text(TemplateId::BuildProps, &ctx),
            "<Project>\n    <PropertyGroup>\n    </PropertyGroup>\n</Project>\n"
        );
        assert_eq!(text(TemplateId::BuildTargets, &ctx), "<Project>\n</Project>\n");
    }
}
