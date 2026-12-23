//! What the user chose about C#, and how the server hears about it: Roslyn asks for its options
//! with `workspace/configuration`, by section names such as
//! `csharp|inlay_hints.dotnet_enable_inlay_hints_for_parameters`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{cleanup::CleanupOptions, lens::LensOptions};

/// Options › Editor de Texto › C#.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LanguageOptions {
    pub inlay_hints: InlayHintOptions,
    /// Colors by what each name is, over the colors by syntax.
    pub semantic_colors: bool,
    /// Show what a refactoring changes before applying it, when it goes beyond one file.
    pub preview_refactorings: bool,
    /// Open what has no source by decompiling it, instead of showing only the signatures.
    pub decompiled_sources: bool,
    /// Open the source of a package when it tells where it is, which may download it.
    pub package_sources: bool,
    /// What the broom does, and whether saving uses it.
    pub cleanup: CleanupOptions,
    /// The indicators above each member.
    pub code_lens: LensOptions,
    /// Which files the server looks for errors in.
    pub analysis: AnalysisScope,
}

/// "Escopo da análise em segundo plano".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AnalysisScope {
    #[default]
    OpenDocuments,
    /// Also files that were never opened. Slower in large solutions.
    Solution,
}

impl Default for LanguageOptions {
    fn default() -> Self {
        Self {
            inlay_hints: InlayHintOptions::default(),
            semantic_colors: true,
            preview_refactorings: true,
            decompiled_sources: true,
            package_sources: true,
            cleanup: CleanupOptions::default(),
            code_lens: LensOptions::default(),
            analysis: AnalysisScope::default(),
        }
    }
}

/// When the inlay hints show.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HintDisplay {
    #[default]
    Always,
    /// Only while `Alt+F1` is held.
    WhilePressed,
    Never,
}

/// "Dicas embutidas". By default only the names of literal arguments show, which are the ones that
/// say nothing by themselves; Visual Studio starts with all of them off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InlayHintOptions {
    pub display: HintDisplay,
    /// Parameter names, by the kind of argument.
    pub literal_parameters: bool,
    pub object_creation_parameters: bool,
    pub indexer_parameters: bool,
    pub other_parameters: bool,
    /// Parameter names that would only repeat what is already there.
    pub suppress_differ_only_by_suffix: bool,
    pub suppress_match_method_intent: bool,
    pub suppress_match_argument_name: bool,
    /// Types, by where they are left out.
    pub variable_types: bool,
    pub lambda_parameter_types: bool,
    pub implicit_object_creation: bool,
    pub collection_expressions: bool,
}

impl Default for InlayHintOptions {
    fn default() -> Self {
        Self {
            display: HintDisplay::Always,
            literal_parameters: true,
            object_creation_parameters: false,
            indexer_parameters: false,
            other_parameters: false,
            suppress_differ_only_by_suffix: true,
            suppress_match_method_intent: true,
            suppress_match_argument_name: true,
            variable_types: false,
            lambda_parameter_types: false,
            implicit_object_creation: false,
            collection_expressions: false,
        }
    }
}

/// One box of the inlay hint options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintKind {
    LiteralParameters,
    ObjectCreationParameters,
    IndexerParameters,
    OtherParameters,
    SuppressDifferOnlyBySuffix,
    SuppressMatchMethodIntent,
    SuppressMatchArgumentName,
    VariableTypes,
    LambdaParameterTypes,
    ImplicitObjectCreation,
    CollectionExpressions,
}

impl InlayHintOptions {
    pub fn kind_mut(&mut self, kind: HintKind) -> &mut bool {
        match kind {
            HintKind::LiteralParameters => &mut self.literal_parameters,
            HintKind::ObjectCreationParameters => &mut self.object_creation_parameters,
            HintKind::IndexerParameters => &mut self.indexer_parameters,
            HintKind::OtherParameters => &mut self.other_parameters,
            HintKind::SuppressDifferOnlyBySuffix => &mut self.suppress_differ_only_by_suffix,
            HintKind::SuppressMatchMethodIntent => &mut self.suppress_match_method_intent,
            HintKind::SuppressMatchArgumentName => &mut self.suppress_match_argument_name,
            HintKind::VariableTypes => &mut self.variable_types,
            HintKind::LambdaParameterTypes => &mut self.lambda_parameter_types,
            HintKind::ImplicitObjectCreation => &mut self.implicit_object_creation,
            HintKind::CollectionExpressions => &mut self.collection_expressions,
        }
    }
}

/// Answers the `items` of a `workspace/configuration` request, in order. `null` where Olaria has
/// no opinion, which leaves the server's default.
pub fn answer(items: &[Value], options: &LanguageOptions) -> Vec<Value> {
    let section = |item: &Value| {
        let on = match item["section"].as_str()? {
            "csharp|background_analysis.dotnet_analyzer_diagnostics_scope"
            | "csharp|background_analysis.dotnet_compiler_diagnostics_scope" => {
                return Some(Value::from(match options.analysis {
                    AnalysisScope::OpenDocuments => "openFiles",
                    AnalysisScope::Solution => "fullSolution",
                }));
            }
            // These two come without the language.
            "navigation.dotnet_navigate_to_decompiled_sources" => Some(options.decompiled_sources),
            "navigation.dotnet_navigate_to_source_link_and_embedded_sources" => {
                Some(options.package_sources)
            }
            name => {
                let name = name.strip_prefix("csharp|inlay_hints.")?;
                inlay_hint(name, &options.inlay_hints)
            }
        };
        on.map(Value::Bool)
    };
    items.iter().map(|item| section(item).unwrap_or_default()).collect()
}

fn inlay_hint(name: &str, hints: &InlayHintOptions) -> Option<bool> {
    let parameters = hints.literal_parameters
        || hints.object_creation_parameters
        || hints.indexer_parameters
        || hints.other_parameters;
    let types = hints.variable_types
        || hints.lambda_parameter_types
        || hints.implicit_object_creation
        || hints.collection_expressions;
    Some(match name {
        "dotnet_enable_inlay_hints_for_parameters" => parameters,
        "dotnet_enable_inlay_hints_for_literal_parameters" => hints.literal_parameters,
        "dotnet_enable_inlay_hints_for_object_creation_parameters" => {
            hints.object_creation_parameters
        }
        "dotnet_enable_inlay_hints_for_indexer_parameters" => hints.indexer_parameters,
        "dotnet_enable_inlay_hints_for_other_parameters" => hints.other_parameters,
        "dotnet_suppress_inlay_hints_for_parameters_that_differ_only_by_suffix" => {
            hints.suppress_differ_only_by_suffix
        }
        "dotnet_suppress_inlay_hints_for_parameters_that_match_method_intent" => {
            hints.suppress_match_method_intent
        }
        "dotnet_suppress_inlay_hints_for_parameters_that_match_argument_name" => {
            hints.suppress_match_argument_name
        }
        "csharp_enable_inlay_hints_for_types" => types,
        "csharp_enable_inlay_hints_for_implicit_variable_types" => hints.variable_types,
        "csharp_enable_inlay_hints_for_lambda_parameter_types" => hints.lambda_parameter_types,
        "csharp_enable_inlay_hints_for_implicit_object_creation" => hints.implicit_object_creation,
        "csharp_enable_inlay_hints_for_collection_expressions" => hints.collection_expressions,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn ask(options: &LanguageOptions, sections: &[&str]) -> Vec<Value> {
        let items: Vec<_> = sections.iter().map(|section| json!({"section": section})).collect();
        answer(&items, options)
    }

    /// Section names copied from what Roslyn 5.13 asks on startup.
    #[test]
    fn answers_in_order_and_leaves_the_rest_to_the_server() {
        let answers = ask(
            &LanguageOptions::default(),
            &[
                "csharp|completion.dotnet_provide_regex_completions",
                "csharp|inlay_hints.dotnet_enable_inlay_hints_for_parameters",
                "visual_basic|inlay_hints.dotnet_enable_inlay_hints_for_parameters",
                "csharp|inlay_hints.dotnet_enable_inlay_hints_for_literal_parameters",
                "csharp|inlay_hints.dotnet_enable_inlay_hints_for_other_parameters",
                "csharp|inlay_hints.csharp_enable_inlay_hints_for_types",
                "razor.format.attribute_indent_style",
            ],
        );
        assert_eq!(
            answers,
            [
                json!(null),
                json!(true),
                json!(null),
                json!(true),
                json!(false),
                json!(false),
                json!(null)
            ]
        );
        assert_eq!(
            answer(&[json!({"scopeUri": "file:///a"})], &LanguageOptions::default()),
            [json!(null)]
        );
    }

    #[test]
    fn the_master_switches_follow_the_boxes() {
        let mut options = LanguageOptions::default();
        options.inlay_hints.literal_parameters = false;
        options.inlay_hints.lambda_parameter_types = true;
        let answers = ask(
            &options,
            &[
                "csharp|inlay_hints.dotnet_enable_inlay_hints_for_parameters",
                "csharp|inlay_hints.csharp_enable_inlay_hints_for_types",
                "csharp|inlay_hints.csharp_enable_inlay_hints_for_lambda_parameter_types",
                "csharp|inlay_hints.csharp_enable_inlay_hints_for_implicit_variable_types",
            ],
        );
        assert_eq!(answers, [json!(false), json!(true), json!(true), json!(false)]);
    }

    #[test]
    fn every_box_has_its_own_section() {
        use HintKind::*;
        let boxes = [
            ("dotnet_enable_inlay_hints_for_literal_parameters", LiteralParameters),
            ("dotnet_enable_inlay_hints_for_object_creation_parameters", ObjectCreationParameters),
            ("dotnet_enable_inlay_hints_for_indexer_parameters", IndexerParameters),
            ("dotnet_enable_inlay_hints_for_other_parameters", OtherParameters),
            (
                "dotnet_suppress_inlay_hints_for_parameters_that_differ_only_by_suffix",
                SuppressDifferOnlyBySuffix,
            ),
            (
                "dotnet_suppress_inlay_hints_for_parameters_that_match_method_intent",
                SuppressMatchMethodIntent,
            ),
            (
                "dotnet_suppress_inlay_hints_for_parameters_that_match_argument_name",
                SuppressMatchArgumentName,
            ),
            ("csharp_enable_inlay_hints_for_implicit_variable_types", VariableTypes),
            ("csharp_enable_inlay_hints_for_lambda_parameter_types", LambdaParameterTypes),
            ("csharp_enable_inlay_hints_for_implicit_object_creation", ImplicitObjectCreation),
            ("csharp_enable_inlay_hints_for_collection_expressions", CollectionExpressions),
        ];
        for (name, kind) in boxes {
            let section = format!("csharp|inlay_hints.{name}");
            for value in [true, false] {
                let mut options = LanguageOptions::default();
                *options.inlay_hints.kind_mut(kind) = value;
                assert_eq!(ask(&options, &[&section]), [json!(value)], "{name}");
            }
        }
    }

    #[test]
    fn old_files_load_with_the_defaults() {
        let options: LanguageOptions =
            serde_json::from_str(r#"{"inlay_hints":{"display":"while-pressed"}}"#).unwrap();
        assert_eq!(options.inlay_hints.display, HintDisplay::WhilePressed);
        assert!(options.inlay_hints.literal_parameters && options.semantic_colors);
        assert!(options.preview_refactorings);
    }

    #[test]
    fn both_kinds_of_errors_follow_the_scope() {
        let sections = [
            "csharp|background_analysis.dotnet_analyzer_diagnostics_scope",
            "csharp|background_analysis.dotnet_compiler_diagnostics_scope",
        ];
        assert_eq!(ask(&LanguageOptions::default(), &sections), ["openFiles", "openFiles"]);
        let options = LanguageOptions { analysis: AnalysisScope::Solution, ..Default::default() };
        assert_eq!(ask(&options, &sections), ["fullSolution", "fullSolution"]);
    }

    #[test]
    fn what_has_no_source_opens_by_default() {
        let sections = [
            "navigation.dotnet_navigate_to_decompiled_sources",
            "navigation.dotnet_navigate_to_source_link_and_embedded_sources",
        ];
        assert_eq!(ask(&LanguageOptions::default(), &sections), [json!(true), json!(true)]);
        let options = LanguageOptions { decompiled_sources: false, ..Default::default() };
        assert_eq!(ask(&options, &sections), [json!(false), json!(true)]);
    }
}
