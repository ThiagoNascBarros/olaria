//! What Olaria needs to know about a project and about build output.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;
use serde_json::Value;

use crate::{
    config::session::{RunChoice, StartupMode},
    dotnet::{
        Dotnet, DotnetError,
        solution::{Project, Solution},
    },
    language::problem::{Problem, Severity, Source},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProjectTraits {
    pub is_executable: bool,
    pub is_web: bool,
    pub is_test: bool,
}

/// Reads from the `.csproj` what the project is.
///
/// shortcut: only looks at the file itself; properties coming from `Directory.Build.props` would require
/// evaluating the project with MSBuild.
pub fn project_traits(file: &Path) -> ProjectTraits {
    let text = fs::read_to_string(file).unwrap_or_default();
    let Ok(document) = roxmltree::Document::parse(text.trim_start_matches('\u{feff}')) else {
        return ProjectTraits::default();
    };
    let sdk = document.root_element().attribute("Sdk").unwrap_or_default();
    let property = |name: &str, value: &str| {
        let mut nodes = document.descendants().filter(|node| node.has_tag_name(name));
        nodes.any(|node| node.text().is_some_and(|text| text.trim().eq_ignore_ascii_case(value)))
    };
    let references_test_sdk = document.descendants().any(|node| {
        let package = node.attribute("Include").unwrap_or_default();
        node.has_tag_name("PackageReference")
            && (package == "Microsoft.NET.Test.Sdk"
                || package.starts_with("xunit.v3")
                || package == "TUnit")
    });
    let is_web = sdk.starts_with("Microsoft.NET.Sdk.Web") || sdk.contains("BlazorWebAssembly");
    let is_test = references_test_sdk || property("IsTestProject", "true");
    let is_executable = is_web
        || sdk.starts_with("Microsoft.NET.Sdk.Worker")
        || property("OutputType", "Exe")
        || property("OutputType", "WinExe");
    ProjectTraits { is_executable: is_executable && !is_test, is_web, is_test }
}

/// Whether the project lists its source files by hand: an old-style project (no `Sdk`) or one with
/// `<Compile Include=…>`. Moving files then needs the `.csproj` edited too.
pub fn lists_compile_items(csproj: &Path) -> bool {
    let text = fs::read_to_string(csproj).unwrap_or_default();
    let Ok(document) = roxmltree::Document::parse(text.trim_start_matches('\u{feff}')) else {
        return false;
    };
    let root = document.root_element();
    let has_sdk = root.attribute("Sdk").is_some()
        || root.children().any(|node| node.has_tag_name("Sdk"))
        || root
            .children()
            .any(|node| node.has_tag_name("Import") && node.attribute("Sdk").is_some());
    !has_sdk
        || document
            .descendants()
            .any(|node| node.has_tag_name("Compile") && node.attribute("Include").is_some())
}

/// The project Start runs, among the `runnable` ones: with [`StartupMode::Single`], the chosen
/// one while it can still run, otherwise the first (also what several projects fall back to); with [`StartupMode::CurrentSelection`], the
/// one around the active file, if it can run.
pub fn startup_for<'a>(
    runnable: &'a [Project],
    choice: &RunChoice,
    active_file: Option<&Path>,
) -> Option<&'a Project> {
    match choice.startup {
        StartupMode::Single | StartupMode::Multiple => {
            let chosen = choice.project.as_deref();
            runnable
                .iter()
                .find(|project| Some(project.file.as_path()) == chosen)
                .or(runnable.first())
        }
        StartupMode::CurrentSelection => {
            let active = active_file?;
            runnable
                .iter()
                .filter(|project| active.starts_with(project.dir()))
                .max_by_key(|project| project.dir().components().count())
        }
    }
}

/// Projects that can be started.
pub fn startup_projects(solution: &Solution) -> Vec<Project> {
    let runnable =
        |project: &&Project| project.exists && project_traits(&project.file).is_executable;
    solution.projects().into_iter().filter(runnable).cloned().collect()
}

fn launch_settings(folder: &Path) -> Value {
    let text = fs::read_to_string(folder.join("Properties/launchSettings.json"));
    let text = text.unwrap_or_default();
    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default()
}

/// What a `launchSettings.json` profile adds to the program.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchProfile {
    pub arguments: Vec<String>,
    pub environment: HashMap<String, String>,
}

/// Reads a profile to start the program without `dotnet run`, as the debugger does.
pub fn launch_profile(project: &Path, name: &str) -> LaunchProfile {
    let settings = launch_settings(project.parent().unwrap_or(project));
    let profile = &settings["profiles"][name];
    let mut environment = HashMap::new();
    if let Some(urls) = profile["applicationUrl"].as_str() {
        environment.insert("ASPNETCORE_URLS".to_owned(), urls.to_owned());
    }
    for (name, value) in profile["environmentVariables"].as_object().into_iter().flatten() {
        environment.insert(name.clone(), value.as_str().unwrap_or_default().to_owned());
    }
    let arguments = split_arguments(profile["commandLineArgs"].as_str().unwrap_or_default());
    LaunchProfile { arguments, environment }
}

/// Splits on spaces, except inside quotes.
fn split_arguments(text: &str) -> Vec<String> {
    let (mut arguments, mut current, mut quoted) = (Vec::new(), None::<String>, false);
    for letter in text.chars() {
        match letter {
            '"' => {
                quoted = !quoted;
                current.get_or_insert_default();
            }
            ' ' if !quoted => arguments.extend(current.take()),
            _ => current.get_or_insert_default().push(letter),
        }
    }
    arguments.extend(current);
    arguments
}

/// Path of the program that the project's build produces.
pub fn target_path(
    dotnet: &Dotnet,
    project: &Path,
    config: &super::configs::BuildConfig,
) -> Result<PathBuf, DotnetError> {
    let file = project.to_string_lossy();
    let property = format!("-p:Configuration={}", config.configuration);
    let platform = format!("-p:Platform={}", config.project_platform());
    let arguments = ["msbuild", &file, "-getProperty:TargetPath", &property, &platform];
    let path = dotnet.capture(&arguments, project.parent().unwrap_or(project))?;
    Ok(PathBuf::from(path.trim()))
}

/// `launchSettings.json` profiles that `dotnet run` understands.
pub fn launch_profiles(project: &Project) -> Vec<String> {
    let settings = launch_settings(project.dir());
    let profiles = settings["profiles"].as_object().into_iter().flatten();
    profiles
        .filter(|(_, profile)| {
            profile["commandName"] == "Project" || profile["commandName"] == "Docker"
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// Whether the profile runs the project in a container ("Container (Dockerfile)").
pub fn is_container_profile(project: &Path, name: &str) -> bool {
    let settings = launch_settings(project.parent().unwrap_or(project));
    settings["profiles"][name]["commandName"] == "Docker"
}

static DIAGNOSTIC: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let pattern = r"^\s*(?<path>/[^(]*?|[^\s(][^(]*?)(?:\((?<line>\d+)(?:,(?<column>\d+))?[^)]*\))?\s*:\s*(?:[\w ]+\s)?(?<kind>error|warning)\s+(?<code>[A-Za-z]+\d+)\s*:\s*(?<message>.*?)(?:\s+\[(?<project>[^\]]+)\])?$";
    Regex::new(pattern).ok()
});

/// Parses a line in the format `file(line,column): error CS0000: text [project]`.
pub fn parse_diagnostic(line: &str) -> Option<Problem> {
    let found = DIAGNOSTIC.as_ref()?.captures(line)?;
    let number = |name: &str| {
        let text = found.name(name)?.as_str();
        Some(text.parse::<u32>().ok()?.saturating_sub(1))
    };
    let mut path = Path::new(found["path"].trim()).to_path_buf();
    if !path.is_absolute() {
        // Errors without a file, like "MSBUILD : error", point to the project.
        path = Path::new(found.name("project")?.as_str()).to_path_buf();
    }
    let position = (number("line").unwrap_or(0), number("column").unwrap_or(0));
    Some(Problem {
        severity: if &found["kind"] == "error" { Severity::Error } else { Severity::Warning },
        code: found["code"].to_owned(),
        message: found["message"].to_owned(),
        path,
        position,
        end: position,
        source: Source::Build,
        project: None,
        help: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_brings_address_variables_and_arguments() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Properties")).unwrap();
        let settings = r#"{"profiles": {"https": {"commandName": "Project",
            "applicationUrl": "https://localhost:7001", "commandLineArgs": "--nome \"Ana Lu\" -v",
            "environmentVariables": {"ASPNETCORE_ENVIRONMENT": "Development"}}}}"#;
        fs::write(dir.path().join("Properties/launchSettings.json"), settings).unwrap();
        let project = dir.path().join("Loja.csproj");
        let profile = launch_profile(&project, "https");
        assert_eq!(profile.arguments, ["--nome", "Ana Lu", "-v"]);
        assert_eq!(profile.environment["ASPNETCORE_URLS"], "https://localhost:7001");
        assert_eq!(profile.environment["ASPNETCORE_ENVIRONMENT"], "Development");
        assert_eq!(launch_profile(&project, "outro"), LaunchProfile::default());
    }

    #[test]
    fn compiler_lines_become_problems() {
        let line =
            "/a b/Pedido.cs(17,23): error CS0103: O nome \"x\" não existe [/a b/Core.csproj]";
        let problem = parse_diagnostic(line).unwrap();
        assert_eq!(problem.path, Path::new("/a b/Pedido.cs"));
        assert_eq!(problem.position, (16, 22));
        assert_eq!(problem.message, "O nome \"x\" não existe");
        assert_eq!((problem.severity, problem.code.as_str()), (Severity::Error, "CS0103"));

        let warning =
            parse_diagnostic("  /x/A.cs(1,2): warning CS8602: texto [/x/a.csproj]").unwrap();
        assert_eq!(warning.severity, Severity::Warning);
    }

    #[test]
    fn errors_without_a_source_file_point_to_the_project() {
        let project =
            parse_diagnostic("/x/a.csproj : error NU1101: pacote [/x/Loja.slnx]").unwrap();
        assert_eq!(project.path, Path::new("/x/a.csproj"));
        let msbuild =
            parse_diagnostic("MSBUILD : error MSB1009: não existe [/x/a.csproj]").unwrap();
        assert_eq!(msbuild.path, Path::new("/x/a.csproj"));
        for noise in ["Compilação com êxito.", "    0 Erro(s)", "  Loja -> /x/Loja.dll", ""] {
            assert_eq!(parse_diagnostic(noise), None, "{noise}");
        }
    }

    fn project(dir: &Path, text: &str) -> Project {
        let file = dir.join("A.csproj");
        fs::write(&file, text).unwrap();
        Project { name: "A".into(), file, exists: true }
    }

    #[test]
    fn startup_follows_the_choice_or_the_active_file() {
        let at = |file: &str| Project { name: file.into(), file: file.into(), exists: true };
        let runnable =
            [at("/p/Api/Api.csproj"), at("/p/Cli/Cli.csproj"), at("/p/Cli/Sub/Sub.csproj")];
        let mut choice =
            RunChoice { project: Some("/p/Cli/Cli.csproj".into()), ..Default::default() };
        let name = |found: Option<&Project>| found.map(|project| project.file.clone());
        assert_eq!(name(startup_for(&runnable, &choice, None)), Some("/p/Cli/Cli.csproj".into()));
        // The chosen project left the solution: back to the first one.
        choice.project = Some("/p/Velho/Velho.csproj".into());
        assert_eq!(name(startup_for(&runnable, &choice, None)), Some("/p/Api/Api.csproj".into()));

        choice.startup = StartupMode::CurrentSelection;
        let active = Path::new("/p/Cli/Sub/Program.cs");
        assert_eq!(
            name(startup_for(&runnable, &choice, Some(active))),
            Some("/p/Cli/Sub/Sub.csproj".into())
        );
        let active = Path::new("/p/Cli/Program.cs");
        assert_eq!(
            name(startup_for(&runnable, &choice, Some(active))),
            Some("/p/Cli/Cli.csproj".into())
        );
        assert_eq!(name(startup_for(&runnable, &choice, Some(Path::new("/p/Lib/A.cs")))), None);
        assert_eq!(name(startup_for(&runnable, &choice, None)), None);
    }

    #[test]
    fn tells_projects_that_list_their_files() {
        let dir = tempfile::tempdir().unwrap();
        let check = |body: &str| {
            let file = dir.path().join("Loja.csproj");
            fs::write(&file, body).unwrap();
            lists_compile_items(&file)
        };
        assert!(!check("<Project Sdk=\"Microsoft.NET.Sdk\" />"));
        assert!(!check("<Project><Sdk Name=\"Microsoft.NET.Sdk\" /></Project>"));
        let listed = "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><Compile Include=\"A.cs\" /></ItemGroup></Project>";
        assert!(check(listed));
        let removed = "<Project Sdk=\"Microsoft.NET.Sdk\"><ItemGroup><Compile Remove=\"A.cs\" /></ItemGroup></Project>";
        assert!(!check(removed));
        let old = "<Project ToolsVersion=\"15.0\" xmlns=\"http://schemas.microsoft.com/developer/msbuild/2003\"><ItemGroup><Compile Include=\"A.cs\" /></ItemGroup></Project>";
        assert!(check(old));
        assert!(!check("não é xml"));
    }

    #[test]
    fn traits_tell_apps_libraries_and_tests_apart() {
        let dir = tempfile::tempdir().unwrap();
        let traits = |text: &str| project_traits(&project(dir.path(), text).file);
        let exe = "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><OutputType>Exe</OutputType></PropertyGroup></Project>";
        assert!(traits(exe).is_executable);
        assert!(!traits("<Project Sdk=\"Microsoft.NET.Sdk\" />").is_executable);
        assert!(traits("\u{feff}<Project Sdk=\"Microsoft.NET.Sdk.Web\" />").is_web);
        let test = exe.replace(
            "</Project>",
            "<ItemGroup><PackageReference Include=\"Microsoft.NET.Test.Sdk\" /></ItemGroup></Project>",
        );
        assert!(traits(&test).is_test && !traits(&test).is_executable);
    }

    #[test]
    fn only_runnable_profiles_are_listed() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Properties")).unwrap();
        let settings = r#"{"profiles": {"https": {"commandName": "Project"}, "IIS Express": {"commandName": "IISExpress"}}}"#;
        fs::write(dir.path().join("Properties/launchSettings.json"), settings).unwrap();
        assert_eq!(launch_profiles(&project(dir.path(), "")), ["https"]);
    }
}
