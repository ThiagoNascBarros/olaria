use std::fs;

use super::*;
use crate::dotnet::msbuild::ProjectTraits;

struct Project {
    _dir: tempfile::TempDir,
    csproj: PathBuf,
}

fn project(name: &str) -> Project {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join(name);
    fs::create_dir(&root).unwrap();
    let csproj = root.join(format!("{name}.csproj"));
    fs::write(&csproj, "<Project Sdk=\"Microsoft.NET.Sdk\" />").unwrap();
    Project { _dir: dir, csproj }
}

impl Project {
    fn root(&self) -> PathBuf {
        self.csproj.parent().unwrap().to_path_buf()
    }

    fn item(&self, template: TemplateId, name: &str, folder: &str) -> NewItem {
        NewItem {
            template,
            name: name.into(),
            folder: self.root().join(folder),
            project: Some(self.csproj.clone()),
            sdk_version: None,
        }
    }
}

#[test]
fn class_in_a_folder_gets_the_folder_namespace() {
    let project = project("Loja");
    fs::create_dir(project.root().join("Modelos")).unwrap();

    let created = project.item(TemplateId::Class, "Pedido", "Modelos").create().unwrap();

    assert_eq!(created, [project.root().join("Modelos/Pedido.cs")]);
    let text = fs::read_to_string(&created[0]).unwrap();
    assert_eq!(text, "namespace Loja.Modelos;\n\ninternal class Pedido\n{\n}\n");
}

#[test]
fn typed_extension_is_kept() {
    let project = project("Loja");
    let plan = project.item(TemplateId::Class, "Pedido.cs", "").plan().unwrap();
    assert_eq!(plan.files[0].0, project.root().join("Pedido.cs"));
    let plan = project.item(TemplateId::Class, "LEIAME.md", "").plan().unwrap();
    assert_eq!(plan.files, [(project.root().join("LEIAME.md"), String::new())]);
    let plan = project.item(TemplateId::GitIgnore, ".gitignore", "").plan().unwrap();
    assert_eq!(plan.files[0].0, project.root().join(".gitignore"));
}

#[test]
fn block_scoped_editorconfig_uses_braces() {
    let project = project("Loja");
    let rules = "root = true\n[*.cs]\ncsharp_style_namespace_declarations = block_scoped:warning\n";
    fs::write(project.root().join(".editorconfig"), rules).unwrap();

    let created = project.item(TemplateId::Interface, "IRepositorio", "").create().unwrap();

    let text = fs::read_to_string(&created[0]).unwrap();
    assert_eq!(text, "namespace Loja\n{\n    internal interface IRepositorio\n    {\n    }\n}\n");
}

#[test]
fn editorconfig_style_and_bom_are_applied() {
    let project = project("Loja");
    let rules = "root = true\n[*.cs]\nindent_style = tab\nend_of_line = crlf\ncharset = utf-8-bom\n\
                 csharp_style_namespace_declarations = block_scoped\n";
    fs::write(project.root().join(".editorconfig"), rules).unwrap();

    let created = project.item(TemplateId::Enum, "Estado", "").create().unwrap();

    let bytes = fs::read(&created[0]).unwrap();
    assert_eq!(&bytes[..3], b"\xEF\xBB\xBF");
    let text = String::from_utf8(bytes[3..].to_vec()).unwrap();
    assert_eq!(text, "namespace Loja\r\n{\r\n\tinternal enum Estado\r\n\t{\r\n\t}\r\n}\r\n");
}

#[test]
fn existing_name_is_refused_and_nothing_is_written() {
    let project = project("Loja");
    fs::write(project.root().join("Pedido.cs"), "original").unwrap();

    let error = project.item(TemplateId::Class, "Pedido", "").create().unwrap_err();

    assert_eq!(error.to_string(), "Já existe Pedido.cs nesta pasta.");
    assert_eq!(fs::read_to_string(project.root().join("Pedido.cs")).unwrap(), "original");
}

#[test]
fn quick_add_creates_the_missing_folders() {
    let project = project("Loja");

    let created = project.item(TemplateId::Class, "Modelos/Dto/Pedido.cs", "").create().unwrap();

    assert_eq!(created, [project.root().join("Modelos/Dto/Pedido.cs")]);
    let text = fs::read_to_string(&created[0]).unwrap();
    assert!(text.starts_with("namespace Loja.Modelos.Dto;\n"));
}

#[test]
fn invalid_names_and_reserved_words_are_refused() {
    let project = project("Loja");
    let error =
        |name: &str| project.item(TemplateId::Class, name, "").create().unwrap_err().to_string();
    assert_eq!(error(""), "Digite um nome.");
    assert_eq!(error("Modelos/ Pedido"), "O nome não pode começar nem terminar com espaço.");
    assert_eq!(error("class"), "Esse nome é uma palavra reservada do C#.");
    assert_eq!(fs::read_dir(project.root()).unwrap().count(), 1);
}

#[test]
fn razor_page_creates_both_files_or_none() {
    let project = project("Site");
    let page = project.item(TemplateId::RazorPage, "Contato", "Pages");
    fs::create_dir(project.root().join("Pages")).unwrap();
    fs::write(project.root().join("Pages/Contato.cshtml.cs"), "existe").unwrap();

    let error = page.create().unwrap_err();

    assert_eq!(error.to_string(), "Já existe Contato.cshtml.cs nesta pasta.");
    assert!(!project.root().join("Pages/Contato.cshtml").exists());

    fs::remove_file(project.root().join("Pages/Contato.cshtml.cs")).unwrap();
    let created = page.create().unwrap();
    assert_eq!(
        created,
        [
            project.root().join("Pages/Contato.cshtml"),
            project.root().join("Pages/Contato.cshtml.cs")
        ]
    );
    let code = fs::read_to_string(&created[1]).unwrap();
    assert!(code.contains("namespace Site.Pages;") && code.contains("public class ContatoModel"));
}

#[test]
fn failed_write_removes_what_it_created() {
    use std::os::unix::fs::PermissionsExt;
    let project = project("Loja");
    let locked = project.root().join("Travada");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let probe = locked.join("teste");
    if fs::write(&probe, "").is_ok() {
        // Running as root: permissions are not enforced, so there is nothing to see here.
        fs::remove_file(probe).unwrap();
        return;
    }

    let error = project.item(TemplateId::Class, "Novas/Pedido", "Travada").create().unwrap_err();

    assert!(matches!(error, ItemError::Io { .. }), "{error}");
    assert_eq!(fs::read_dir(&locked).unwrap().count(), 0);
}

#[test]
fn without_project_the_namespace_is_the_type_name() {
    let dir = tempfile::tempdir().unwrap();
    let item = NewItem {
        template: TemplateId::Class,
        name: "Avulsa".into(),
        folder: dir.path().into(),
        project: None,
        sdk_version: None,
    };
    let plan = item.plan().unwrap();
    assert!(plan.files[0].1.starts_with("namespace Avulsa;"));
}

/// Every C# model and a `.resx` build together in a real console project (CA-012.11, CA-012.12).
#[test]
#[ignore = "precisa do SDK do .NET"]
fn generated_code_builds_with_the_sdk() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Gerados");
    let created = std::process::Command::new("dotnet")
        .args(["new", "console", "-n", "Gerados", "-o"])
        .arg(&root)
        .output()
        .unwrap();
    assert!(created.status.success(), "{created:?}");
    let csproj = root.join("Gerados.csproj");
    let models = [
        (TemplateId::Class, "Pedido"),
        (TemplateId::Interface, "IPedido"),
        (TemplateId::Enum, "Estado"),
        (TemplateId::Record, "Cliente"),
        (TemplateId::Struct, "Ponto"),
        (TemplateId::StaticClass, "Ajuda"),
        (TemplateId::EmptyCode, "Vazio"),
        (TemplateId::Resources, "Textos"),
    ];
    for (template, name) in models {
        let item = NewItem {
            template,
            name: name.into(),
            folder: root.join("Modelos"),
            project: Some(csproj.clone()),
            sdk_version: None,
        };
        item.create().unwrap();
    }
    let built = std::process::Command::new("dotnet").arg("build").arg(&csproj).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stdout));
}

#[test]
fn the_tree_shows_only_nodes_with_models() {
    let console = available(&ProjectTraits::default());
    assert_eq!(groups(&console), ["C#", "C#/Código", "C#/Dados", "C#/Geral", "C#/Web"]);
    let web = available(&ProjectTraits { is_web: true, ..ProjectTraits::default() });
    let web = groups(&web);
    assert!(web.ends_with(&["C#/ASP.NET Core", "C#/ASP.NET Core/Código", "C#/ASP.NET Core/Web"]));
}

#[test]
fn a_node_holds_the_models_below_it() {
    let controller = template(TemplateId::ApiController);
    assert_eq!(controller.group(), "C#/ASP.NET Core/Código");
    assert!(in_group(controller, "C#") && in_group(controller, "C#/ASP.NET Core"));
    assert!(!in_group(controller, "C#/Código") && !in_group(controller, "C#/ASP"));
    assert_eq!(template(TemplateId::RazorPage).group(), "C#/ASP.NET Core/Web");
    assert_eq!(template(TemplateId::Html).group(), "C#/Web");
    assert!(catalog().iter().all(|template| !template.description().is_empty()));
}
