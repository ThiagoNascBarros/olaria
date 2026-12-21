//! Adding and removing projects of a solution, with a fake `dotnet` and with the installed SDK.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

use std::{fs, io::ErrorKind, os::unix::fs::PermissionsExt, path::Path, process::Command};

use olaria_core::dotnet::{
    Dotnet,
    project::NewProject,
    solution::Solution,
    solution_projects::{ProjectEditError, add_project, remove_project},
    templates::instantiate::TemplateChoice,
};

fn fake_dotnet(dir: &Path, script: &str) -> Dotnet {
    let path = dir.join("dotnet-falso");
    fs::write(&path, format!("#!/bin/sh\necho \"$@\" >> \"{}/chamadas\"\n{script}", dir.display()))
        .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    while matches!(
        Command::new(&path).arg("--version").output(),
        Err(error) if error.kind() == ErrorKind::ExecutableFileBusy
    ) {}
    Dotnet::new(path)
}

fn request(name: &str) -> NewProject {
    NewProject {
        name: name.into(),
        location: "/nao/usado".into(),
        solution: None,
        template: TemplateChoice::console_with(false, false),
    }
}

fn solution_with(dir: &Path, projects: &[&str]) -> std::path::PathBuf {
    let lines: String = projects
        .iter()
        .map(|name| format!("  <Project Path=\"{name}/{name}.csproj\" />\n"))
        .collect();
    let file = dir.join("Loja.slnx");
    fs::write(&file, format!("<Solution>\n{lines}</Solution>\n")).unwrap();
    for name in projects {
        fs::create_dir_all(dir.join(name)).unwrap();
        fs::write(dir.join(format!("{name}/{name}.csproj")), "<Project />").unwrap();
    }
    file
}

#[test]
fn adds_to_a_solution_folder_or_to_the_root() {
    let tools = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let solution = solution_with(dir.path(), &["Loja.Api"]);
    fs::create_dir(dir.path().join("Novo")).unwrap();
    fs::write(dir.path().join("Novo/Novo.csproj"), "<Project />").unwrap();
    let dotnet = fake_dotnet(tools.path(), "exit 0");

    let novo = dir.path().join("Novo/Novo.csproj");
    add_project(&dotnet, &solution, &novo, Some("Fontes/Testes"), &|_| {}).unwrap();
    add_project(&dotnet, &solution, &novo, None, &|_| {}).unwrap();
    let calls = fs::read_to_string(tools.path().join("chamadas")).unwrap();
    let expected = format!(
        "--version\nsln {s} add {n} --solution-folder Fontes/Testes\nsln {s} add {n} --in-root\n",
        s = solution.display(),
        n = novo.display()
    );
    assert_eq!(calls, expected);

    let api = dir.path().join("Loja.Api/Loja.Api.csproj");
    let error = add_project(&dotnet, &solution, &api, None, &|_| {}).unwrap_err();
    assert!(matches!(error, ProjectEditError::AlreadyInSolution(_)));
    assert_eq!(error.to_string(), "Loja.Api já faz parte da solução.");
}

#[test]
fn a_failed_add_deletes_the_new_project_folder() {
    let tools = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let solution = solution_with(dir.path(), &["Loja.Api"]);
    let dotnet = fake_dotnet(
        tools.path(),
        r#"case "$1 $2" in
             "--version ") echo 10.0.116 ;;
             "new console") mkdir -p "$9" && touch "$9/$9.csproj" ;;
             *) echo "solução corrompida" >&2; exit 1 ;;
           esac"#,
    );
    let error =
        request("Loja.Novo").create_in_solution(&dotnet, &solution, None, &|_| {}).unwrap_err();
    assert!(error.to_string().contains("solução corrompida"), "{error}");
    assert!(!dir.path().join("Loja.Novo").exists());
    let hidden = fs::read_dir(dir.path()).unwrap().flatten();
    assert!(hidden.into_iter().all(|e| !e.file_name().to_string_lossy().starts_with('.')));
}

#[test]
fn removing_a_missing_project_takes_it_out_by_hand() {
    let tools = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let solution = solution_with(dir.path(), &["Loja.Api", "Velho"]);
    fs::remove_dir_all(dir.path().join("Velho")).unwrap();
    let dotnet = fake_dotnet(tools.path(), "echo 'projeto não encontrado' >&2; exit 1");

    remove_project(&dotnet, &solution, &dir.path().join("Velho/Velho.csproj"), &|_| {}).unwrap();
    let projects = Solution::open(&solution).unwrap();
    let names: Vec<_> = projects.projects().iter().map(|p| p.name.clone()).collect();
    assert_eq!(names, ["Loja.Api"]);
    assert!(dir.path().join("Loja.Api/Loja.Api.csproj").exists());
}

/// Requires the .NET SDK: `cargo test -- --ignored`.
#[test]
#[ignore = "usa o .NET SDK instalado"]
fn adds_and_removes_with_the_real_sdk_in_sln_and_slnx() {
    let dotnet = Dotnet::locate(Path::new("/"));
    for format in ["sln", "slnx"] {
        let dir = tempfile::tempdir().unwrap();
        let created = Command::new("dotnet")
            .args(["new", "sln", "--format", format, "-n", "Loja"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(created.status.success(), "{created:?}");
        let solution = dir.path().join(format!("Loja.{format}"));

        let csproj = request("Loja.Api").create_in_solution(&dotnet, &solution, None, &|_| {});
        let csproj = csproj.unwrap();
        let names = |solution: &Path| {
            let opened = Solution::open(solution).unwrap();
            opened.projects().iter().map(|p| p.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names(&solution), ["Loja.Api"], "{format}");
        remove_project(&dotnet, &solution, &csproj, &|_| {}).unwrap();
        assert!(names(&solution).is_empty(), "{format}");
        assert!(csproj.is_file(), "os arquivos ficam no disco");
    }
}
