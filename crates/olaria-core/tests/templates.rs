//! Templates of the installed SDK: reading the real catalog and creating each kind of project.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

use std::{collections::BTreeMap, path::Path, process::Command};

use olaria_core::dotnet::{
    Dotnet,
    project::NewProject,
    templates::{Language, discovery, instantiate::TemplateChoice},
};

fn home() -> std::path::PathBuf {
    std::env::var_os("HOME").map(Into::into).unwrap()
}

#[test]
#[ignore = "precisa do .NET SDK instalado"]
fn the_sdk_catalog_has_the_common_project_templates_in_portuguese() {
    let dotnet = Dotnet::locate(&home());
    let catalog = discovery::load(&dotnet, &home(), Path::new("/")).unwrap();
    let names: Vec<&str> = catalog.templates.iter().map(|t| t.short_name.as_str()).collect();
    for short in [
        "console", "classlib", "webapi", "mvc", "blazor", "worker", "xunit", "mstest", "nunit",
        "grpc",
    ] {
        assert!(names.contains(&short), "{short} não está em {names:?}");
    }
    assert!(!names.contains(&"class"), "modelos de item não entram");
    let console = catalog
        .templates
        .iter()
        .find(|t| t.short_name == "console" && t.language == Language::CSharp)
        .unwrap();
    assert_eq!(console.name, "Aplicativo do Console");
}

#[test]
#[ignore = "precisa do .NET SDK instalado e de acesso ao NuGet"]
fn each_kind_of_project_is_created_and_builds() {
    let dotnet = Dotnet::locate(&home());
    let catalog = discovery::load(&dotnet, &home(), Path::new("/")).unwrap();
    let location = tempfile::tempdir().unwrap();
    for short in [
        "webapi", "classlib", "blazor", "worker", "xunit", "mstest", "nunit", "mvc", "razor",
        "grpc",
    ] {
        let template = catalog
            .templates
            .iter()
            .find(|t| {
                t.language == Language::CSharp
                    && (t.short_name == short || (short == "razor" && t.short_name == "webapp"))
            })
            .unwrap_or_else(|| panic!("{short} não encontrado"));
        let name = format!("Proj{}", short.replace('-', ""));
        let request = NewProject {
            name: name.clone(),
            location: location.path().to_path_buf(),
            solution: Some(format!("Sol{short}")),
            template: TemplateChoice::new(template, &BTreeMap::new(), &name),
        };
        let layout = request.create(&dotnet, &|_| {}).unwrap();
        assert!(layout.project_file.is_file(), "{short}: {}", layout.project_file.display());
        let built = Command::new(dotnet.program())
            .args(["build", "-nologo", "-v", "q"])
            .current_dir(&layout.root)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{short} não compilou:\n{}",
            String::from_utf8_lossy(&built.stdout)
        );
    }
}
