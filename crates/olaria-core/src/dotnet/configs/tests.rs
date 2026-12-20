use std::fs;

use super::*;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/configs");

/// A solution file in a temporary folder, with its project on disk.
fn solution(name: &str, text: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("L")).unwrap();
    fs::write(dir.path().join("L/L.csproj"), "<Project Sdk=\"Microsoft.NET.Sdk\" />").unwrap();
    let file = dir.path().join(name);
    fs::write(&file, text).unwrap();
    (dir, file)
}

fn sln() -> (tempfile::TempDir, PathBuf) {
    solution("B.sln", &fs::read_to_string(format!("{FIXTURES}/dotnet-new.sln")).unwrap())
}

const SLNX: &str = "<Solution>\n  <Project Path=\"L/L.csproj\" />\n</Solution>\n";

#[test]
fn reads_the_sln_of_dotnet_new() {
    let (dir, file) = sln();
    let configs = SolutionConfigs::read(&file).unwrap();
    assert_eq!(configs.configurations, ["Debug", "Release"]);
    assert_eq!(configs.platforms, ["Any CPU", "x64", "x86"]);
    let project = dir.path().join("L/L.csproj");
    assert_eq!(configs.projects, std::slice::from_ref(&project));
    let x64 = configs.project(&BuildConfig::new("Release", "x64"), &project);
    assert_eq!(x64, ProjectConfig { config: BuildConfig::new("Release", "Any CPU"), build: true });
    assert!(configs.is_trivial(&BuildConfig::debug()));
    assert!(!configs.is_trivial(&BuildConfig::new("Debug", "x64")));
}

#[test]
fn writing_the_sln_unchanged_keeps_every_byte() {
    let (_dir, file) = sln();
    let before = fs::read(&file).unwrap();
    SolutionConfigs::read(&file).unwrap().write(&file).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&fs::read(&file).unwrap()),
        String::from_utf8_lossy(&before)
    );
}

#[test]
fn new_configuration_in_the_sln_copies_another() {
    let (dir, file) = sln();
    let mut configs = SolutionConfigs::read(&file).unwrap();
    configs.add(ConfigList::Configuration, "Staging", Some("Release"), false).unwrap();
    let project = dir.path().join("L/L.csproj");
    let staging = BuildConfig::new("Staging", "Any CPU");
    configs.set_project(
        &staging,
        &project,
        ProjectConfig { config: BuildConfig::new("Release", "Any CPU"), build: false },
    );
    configs.write(&file).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("\t\tStaging|Any CPU = Staging|Any CPU"), "{text}");
    assert!(text.contains(".Staging|x64.ActiveCfg = Release|Any CPU"), "{text}");
    assert!(!text.contains(".Staging|Any CPU.Build.0"), "{text}");
    assert!(text.contains("HideSolutionNode = FALSE"));
    let again = SolutionConfigs::read(&file).unwrap();
    assert_eq!(again.configurations, ["Debug", "Release", "Staging"]);
    assert!(!again.project(&staging, &project).build);
}

#[test]
fn slnx_without_configurations_is_debug_release_any_cpu() {
    let (_dir, file) = solution("A.slnx", SLNX);
    let configs = SolutionConfigs::read(&file).unwrap();
    assert!(configs.implicit);
    assert_eq!(configs.configurations, ["Debug", "Release"]);
    assert_eq!(configs.platforms, ["Any CPU"]);
    // Nothing changed: nothing is written.
    configs.write(&file).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), SLNX);
}

#[test]
fn slnx_gets_its_configurations_and_project_rules() {
    let (dir, file) = solution("A.slnx", SLNX);
    let project = dir.path().join("L/L.csproj");
    let mut configs = SolutionConfigs::read(&file).unwrap();
    configs.add(ConfigList::Configuration, "Staging", Some("Release"), true).unwrap();
    configs.add(ConfigList::Platform, "x64", Some("Any CPU"), false).unwrap();
    let release = BuildConfig::new("Release", "Any CPU");
    configs.set_project(
        &release,
        &project,
        ProjectConfig { config: BuildConfig::debug(), build: false },
    );
    configs.write(&file).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with("<Solution>\n  <Configurations>\n    <BuildType Name=\"Debug\" />"),
        "{text}"
    );
    assert!(text.contains("<Platform Name=\"x64\" />"), "{text}");
    assert!(
        text.contains("<BuildType Solution=\"Release|Any CPU\" Project=\"Debug\" />"),
        "{text}"
    );
    assert!(text.contains("<Build Solution=\"Release|Any CPU\" Project=\"false\" />"), "{text}");
    // x64 of the solution is Any CPU in the project, as "copy from Any CPU" said.
    assert!(text.contains("<Platform Solution=\"Debug|x64\" Project=\"Any CPU\" />"), "{text}");
    let again = SolutionConfigs::read(&file).unwrap();
    assert_eq!(again.configurations, configs.configurations);
    assert_eq!(again.platforms, configs.platforms);
    for pair in configs.pairs() {
        assert_eq!(again.project(&pair, &project), configs.project(&pair, &project), "{pair:?}");
    }
}

#[test]
fn slnx_rules_accept_wildcards() {
    let text = "<Solution>\n  <Project Path=\"L/L.csproj\">\n    <BuildType Solution=\"Release|*\" Project=\"Debug\" />\n    <Build Project=\"false\" />\n  </Project>\n</Solution>\n";
    let (dir, file) = solution("A.slnx", text);
    let configs = SolutionConfigs::read(&file).unwrap();
    let project = dir.path().join("L/L.csproj");
    let used = configs.project(&BuildConfig::new("Release", "Any CPU"), &project);
    assert_eq!(used, ProjectConfig { config: BuildConfig::debug(), build: false });
    assert!(!configs.project(&BuildConfig::debug(), &project).build);
}

#[test]
fn rename_and_remove_follow_the_names() {
    let (dir, file) = sln();
    let project = dir.path().join("L/L.csproj");
    let mut configs = SolutionConfigs::read(&file).unwrap();
    configs.rename(ConfigList::Configuration, "Release", "Producao").unwrap();
    assert_eq!(configs.configurations, ["Debug", "Producao"]);
    let used = configs.project(&BuildConfig::new("Producao", "x64"), &project);
    assert_eq!(used.config, BuildConfig::new("Producao", "Any CPU"));
    assert!(matches!(
        configs.rename(ConfigList::Configuration, "Debug", "producao"),
        Err(ConfigError::Exists(_))
    ));
    assert!(matches!(
        configs.add(ConfigList::Platform, "a|b", None, false),
        Err(ConfigError::BadName)
    ));
    configs.remove(ConfigList::Platform, "x86").unwrap();
    configs.remove(ConfigList::Platform, "x64").unwrap();
    assert!(matches!(configs.remove(ConfigList::Platform, "Any CPU"), Err(ConfigError::LastOne)));
}

#[test]
fn build_plan_builds_the_solution_or_each_project() {
    let (dir, file) = sln();
    let project = dir.path().join("L/L.csproj");
    let mut configs = SolutionConfigs::read(&file).unwrap();
    let plan = build_plan(&file, &configs, &BuildConfig::new("Release", "Any CPU"));
    assert_eq!(
        plan,
        [BuildStep { target: file.clone(), configuration: "Release".into(), platform: None }]
    );
    let plan = build_plan(&file, &configs, &BuildConfig::new("Release", "x64"));
    assert_eq!(
        plan,
        [BuildStep { target: project.clone(), configuration: "Release".into(), platform: None }]
    );
    let staging = BuildConfig::new("Debug", "Any CPU");
    configs.set_project(
        &staging,
        &project,
        ProjectConfig { config: staging.clone(), build: false },
    );
    assert!(build_plan(&file, &configs, &staging).is_empty());
}
