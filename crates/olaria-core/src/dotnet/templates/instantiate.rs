//! Arguments of `dotnet new` for a chosen template.

use std::ffi::OsString;

use super::{Language, ParameterKind, Template, Values};

/// The template and the options chosen on "Informações adicionais", ready for `dotnet new`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateChoice {
    pub identity: String,
    pub short_name: String,
    pub language: Language,
    /// `(--option, value)` only for values different from the default.
    pub options: Vec<(String, String)>,
    /// The template has a Framework parameter; without a choice, the active SDK one is passed.
    pub has_framework: bool,
    /// Option that skips the restore (`--no-restore`), if the template has it.
    pub skip_restore: Option<String>,
    /// Files to open after creating, relative to the project folder, with the project name in
    /// place of `source_name`.
    pub primary_outputs: Vec<String>,
}

impl TemplateChoice {
    /// The console app of OLARIA-001, for when the catalog could not be read.
    pub fn console() -> Self {
        Self {
            identity: "Microsoft.Common.Console.CSharp".into(),
            short_name: "console".into(),
            language: Language::CSharp,
            options: Vec::new(),
            has_framework: true,
            skip_restore: Some("--no-restore".into()),
            primary_outputs: vec!["Program.cs".into()],
        }
    }

    /// The console app with the two options that OLARIA-001 offered.
    pub fn console_with(use_program_main: bool, aot: bool) -> Self {
        let mut choice = Self::console();
        if use_program_main {
            choice.options.push(("--use-program-main".into(), "true".into()));
        }
        if aot {
            choice.options.push(("--aot".into(), "true".into()));
        }
        choice
    }

    pub fn new(template: &Template, values: &Values, project_name: &str) -> Self {
        let mut options = Vec::new();
        for parameter in &template.parameters {
            let Some((_, value)) =
                values.iter().find(|(key, _)| key.eq_ignore_ascii_case(&parameter.name))
            else {
                continue;
            };
            let same = match parameter.kind {
                ParameterKind::Bool { default, .. } => {
                    value.eq_ignore_ascii_case(&default.to_string())
                }
                _ => *value == parameter.default_value(),
            };
            // The framework is always passed when chosen: the template default may be newer than
            // the SDK that will build it.
            let is_framework = parameter.name.eq_ignore_ascii_case("Framework");
            let skip = value.is_empty() || parameter.name.eq_ignore_ascii_case("skipRestore");
            if (!same || is_framework) && !skip {
                options.push((parameter.option.clone(), value.clone()));
            }
        }
        let rename = |path: &String| match &template.source_name {
            Some(source) if !source.is_empty() => path.replace(source.as_str(), project_name),
            _ => path.clone(),
        };
        Self {
            identity: template.identity.clone(),
            short_name: template.short_name.clone(),
            language: template.language,
            options,
            has_framework: template.parameter("Framework").is_some(),
            skip_restore: template
                .parameter("skipRestore")
                .map(|parameter| parameter.option.clone()),
            primary_outputs: template.primary_outputs.iter().map(rename).collect(),
        }
    }

    pub fn project_extension(&self) -> &'static str {
        self.language.project_extension()
    }

    /// `dotnet new <template> …` creating `name` in `output`. `framework` is the active SDK one,
    /// used only when no framework was chosen.
    pub fn args(&self, name: &str, output: &str, framework: Option<&str>) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec!["new".into(), self.short_name.clone().into()];
        if self.language != Language::None {
            args.extend(["--language".into(), self.language.label().into()]);
        }
        if let Some(option) = &self.skip_restore {
            args.push(option.into());
        }
        let chose_framework = self.options.iter().any(|(option, _)| option == "--framework");
        if let Some(framework) = framework.filter(|_| self.has_framework && !chose_framework) {
            args.extend(["--framework".into(), framework.into()]);
        }
        args.extend(["--name".into(), name.into(), "--output".into(), output.into()]);
        for (option, value) in &self.options {
            args.extend([option.into(), value.into()]);
        }
        args
    }
}

/// Files listed by `dotnet new --dry-run`, in English (`Create: ./Program.cs`) or Portuguese.
pub fn dry_run_files(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix("Create:").or_else(|| line.strip_prefix("Criar:"))?;
            Some(rest.trim().trim_start_matches("./").to_owned())
        })
        .filter(|path| !path.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dotnet::templates::{Parameter, TemplateKind, TemplateSource};

    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect()
    }

    fn api() -> Template {
        let parameter = |name: &str, option: &str, kind| Parameter {
            name: name.into(),
            label: name.into(),
            description: String::new(),
            kind,
            visible_in_ide: true,
            enabled_when: None,
            option: option.into(),
        };
        Template {
            identity: "Microsoft.Web.WebApi.CSharp.10.0".into(),
            group_identity: None,
            short_name: "webapi".into(),
            name: "API".into(),
            description: String::new(),
            author: "Microsoft".into(),
            language: Language::CSharp,
            kind: TemplateKind::Project,
            classifications: vec![],
            platforms: vec![],
            project_type: crate::dotnet::templates::ProjectType::Web,
            parameters: vec![
                parameter(
                    "Framework",
                    "--framework",
                    ParameterKind::Choice { choices: vec![], default: "net10.0".into() },
                ),
                parameter(
                    "skipRestore",
                    "--no-restore",
                    ParameterKind::Bool { default: false, invert: false },
                ),
                parameter(
                    "DisableOpenAPI",
                    "--no-openapi",
                    ParameterKind::Bool { default: false, invert: true },
                ),
                parameter(
                    "auth",
                    "--auth",
                    ParameterKind::Choice { choices: vec![], default: "None".into() },
                ),
            ],
            computed: Default::default(),
            source: TemplateSource::Sdk("10.0.16".into()),
            precedence: 0,
            source_name: Some("Company.WebApplication1".into()),
            primary_outputs: vec!["Company.WebApplication1.csproj".into()],
            default_name: None,
        }
    }

    #[test]
    fn console_keeps_the_arguments_of_olaria_001() {
        let choice = TemplateChoice::console_with(true, true);
        assert_eq!(
            strings(&choice.args("App", ".", Some("net10.0"))),
            [
                "new",
                "console",
                "--language",
                "C#",
                "--no-restore",
                "--framework",
                "net10.0",
                "--name",
                "App",
                "--output",
                ".",
                "--use-program-main",
                "true",
                "--aot",
                "true",
            ]
        );
    }

    #[test]
    fn only_values_different_from_the_default_are_passed() {
        let mut values = Values::new();
        values.insert("DisableOpenAPI".into(), "true".into());
        values.insert("auth".into(), "None".into());
        values.insert("skipRestore".into(), "true".into());
        let choice = TemplateChoice::new(&api(), &values, "Loja.Api");
        assert_eq!(choice.options, [("--no-openapi".to_owned(), "true".to_owned())]);
        assert_eq!(choice.primary_outputs, ["Loja.Api.csproj"]);
        assert_eq!(
            strings(&choice.args("Loja.Api", "Loja.Api", Some("net10.0"))),
            [
                "new",
                "webapi",
                "--language",
                "C#",
                "--no-restore",
                "--framework",
                "net10.0",
                "--name",
                "Loja.Api",
                "--output",
                "Loja.Api",
                "--no-openapi",
                "true",
            ]
        );
    }

    #[test]
    fn a_chosen_framework_replaces_the_sdk_one() {
        let mut values = Values::new();
        values.insert("Framework".into(), "net9.0".into());
        let args =
            strings(&TemplateChoice::new(&api(), &values, "A").args("A", ".", Some("net10.0")));
        assert_eq!(args.iter().filter(|arg| *arg == "--framework").count(), 1);
        assert!(args.ends_with(&["--framework".to_owned(), "net9.0".to_owned()]));
    }

    #[test]
    fn reads_the_dry_run_output_in_both_languages() {
        let english =
            "File actions would have been taken:\n  Create: ./T.csproj\n  Create: ./UnitTest1.cs\n";
        assert_eq!(dry_run_files(english), ["T.csproj", "UnitTest1.cs"]);
        let portuguese = "As ações de arquivo seriam tomadas:\n  Criar: Program.cs\n\nProcessando…";
        assert_eq!(dry_run_files(portuguese), ["Program.cs"]);
    }
}
