//! End-to-end project creation, with a fake `dotnet` and with the installed SDK.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

use std::{
    fs, io::ErrorKind, os::unix::fs::PermissionsExt, path::Path, process::Command, sync::Mutex,
};

use olaria_core::{
    dotnet::{
        Dotnet, DotnetError,
        project::{CreateError, NewProject},
        solution::Solution,
        templates::instantiate::TemplateChoice,
    },
    support::process::Cancel,
};

fn request(location: &Path, solution: Option<&str>) -> NewProject {
    NewProject {
        name: "Café.Cli".into(),
        location: location.to_path_buf(),
        solution: solution.map(Into::into),
        template: TemplateChoice::console_with(true, false),
    }
}

fn fake_dotnet(dir: &Path, script: &str) -> Dotnet {
    let path = dir.join("dotnet-falso");
    fs::write(&path, format!("#!/bin/sh\n{script}")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    // A parallel test may have forked with this file still open for writing, and until its
    // child switches programs the system refuses to execute it.
    while matches!(
        Command::new(&path).arg("--version").output(),
        Err(error) if error.kind() == ErrorKind::ExecutableFileBusy
    ) {}
    Dotnet::new(path)
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn failure_midway_leaves_nothing_behind() {
    let tools = tempfile::tempdir().unwrap();
    let location = tempfile::tempdir().unwrap();
    let dotnet = fake_dotnet(
        tools.path(),
        r#"case "$1 $2" in
             "--version ") echo 10.0.116 ;;
             "new sln") touch parcial.slnx ;;
             *) echo "disco cheio" >&2; exit 73 ;;
           esac"#,
    );

    let error = request(location.path(), Some("Sol")).create(&dotnet, &|_| {}).unwrap_err();

    assert!(error.to_string().contains("disco cheio"), "{error}");
    assert_eq!(names_in(location.path()), Vec::<String>::new());
}

#[test]
fn existing_folder_is_never_touched() {
    let location = tempfile::tempdir().unwrap();
    let existing = location.path().join("Sol");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("meu.txt"), "importante").unwrap();

    let error = request(location.path(), Some("Sol"))
        .create(&Dotnet::new("/nao/usado"), &|_| {})
        .unwrap_err();

    assert!(matches!(error, CreateError::AlreadyExists(path) if path == existing));
    assert_eq!(names_in(&existing), ["meu.txt"]);
}

#[test]
fn missing_sdk_does_not_create_the_location() {
    let parent = tempfile::tempdir().unwrap();
    let location = parent.path().join("projetos");

    let error = request(&location, None).create(&Dotnet::new("/nao/existe"), &|_| {}).unwrap_err();

    assert!(matches!(error, CreateError::Dotnet(DotnetError::NotFound)));
    assert!(!location.exists());
}

#[test]
fn output_bigger_than_the_pipe_does_not_deadlock() {
    let tools = tempfile::tempdir().unwrap();
    let dotnet = fake_dotnet(
        tools.path(),
        "yes linha | head -n 50000 >&2; yes linha | head -n 50000; printf '\\377\\n'",
    );
    let lines = Mutex::new(0);
    dotnet.run(&[], tools.path(), &|_| *lines.lock().unwrap() += 1).unwrap();
    assert_eq!(*lines.lock().unwrap(), 100_002);
}

/// Requires the .NET SDK: `cargo test -- --ignored`.
#[test]
#[ignore = "usa o .NET SDK instalado"]
fn created_project_opens_and_builds_with_the_real_sdk() {
    for solution in [Some("Minha-Sol"), None] {
        let location = tempfile::Builder::new().prefix("com espaço ").tempdir().unwrap();
        let layout = request(location.path(), solution)
            .create(&Dotnet::locate(Path::new("/")), &|_| {})
            .unwrap();

        let opened = Solution::open(&layout.solution_file).unwrap();
        let projects = opened.projects();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].file, layout.project_file);
        assert!(projects[0].exists);

        let status =
            Command::new("dotnet").args(["run", "--project"]).arg(&layout.project_file).output();
        let output = status.unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "Hello, World!", "{output:?}");
    }
}

#[test]
fn cancelling_stops_the_process_and_its_children() {
    let tools = tempfile::tempdir().unwrap();
    let dotnet = fake_dotnet(
        tools.path(),
        "[ \"$1\" = --version ] && exit; echo inicio; sleep 60 & sleep 60",
    );
    let cancel = Cancel::default();
    let start = std::time::Instant::now();
    let result = dotnet.run_until(&[], tools.path(), &cancel, &|line| {
        if line == "inicio" {
            cancel.cancel();
        }
    });
    assert!(matches!(result, Err(DotnetError::Cancelled)));
    assert!(start.elapsed().as_secs() < 30);
    assert!(matches!(
        dotnet.run_until(&[], tools.path(), &cancel, &|_| {}),
        Err(DotnetError::Cancelled)
    ));
}
