//! Limpeza de Código (OLARIA-044): which fixes each profile has, and how to ask the server for them.
//!
//! For a range of the whole file, Roslyn offers every fix it knows of there, also of rules too
//! weak to show in the error list. Each says who made it in `data.CustomTags`, whatever the
//! language of its title is. "Fix all" only works on a range close to a place with the problem,
//! and the first change of the single fix tells where that is.

use std::{collections::HashSet, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Repeating a fix must end: this many different ones in a file are more than enough.
pub const MOST_STEPS: usize = 200;

/// One line of "Correções", in the order they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Fixer {
    RemoveUsings,
    Namespace,
    Accessibility,
    ModifierOrder,
    Readonly,
    Var,
    This,
    Names,
    Casts,
    NewExpression,
    Initializers,
    CollectionExpressions,
    AutoProperty,
    InlineDeclaration,
    CompoundAssignment,
    NullChecks,
    PatternMatching,
    SwitchExpression,
    IndexAndRange,
    LocalFunction,
    UsingStatement,
    ConditionalExpression,
    UnusedVariables,
    Parentheses,
    ExpressionBody,
    PrimaryConstructor,
    Braces,
    SortUsings,
    Format,
}

impl Fixer {
    pub const ALL: [Self; 29] = [
        Self::RemoveUsings,
        Self::Namespace,
        Self::Accessibility,
        Self::ModifierOrder,
        Self::Readonly,
        Self::Var,
        Self::This,
        Self::Names,
        Self::Casts,
        Self::NewExpression,
        Self::Initializers,
        Self::CollectionExpressions,
        Self::AutoProperty,
        Self::InlineDeclaration,
        Self::CompoundAssignment,
        Self::NullChecks,
        Self::PatternMatching,
        Self::SwitchExpression,
        Self::IndexAndRange,
        Self::LocalFunction,
        Self::UsingStatement,
        Self::ConditionalExpression,
        Self::UnusedVariables,
        Self::Parentheses,
        Self::ExpressionBody,
        Self::PrimaryConstructor,
        Self::Braces,
        Self::SortUsings,
        Self::Format,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::RemoveUsings => "Remover usings desnecessários",
            Self::Namespace => "Aplicar preferência de declaração de namespace",
            Self::Accessibility => "Aplicar modificadores de acessibilidade",
            Self::ModifierOrder => "Ordenar modificadores",
            Self::Readonly => "Tornar campos somente leitura",
            Self::Var => "Aplicar preferências de 'var'",
            Self::This => "Aplicar preferências de 'this.'",
            Self::Names => "Simplificar nomes e usar palavras-chave do C#",
            Self::Casts => "Remover conversões desnecessárias",
            Self::NewExpression => "Usar 'new()' quando o tipo é evidente",
            Self::Initializers => "Usar inicializadores de objeto e de coleção",
            Self::CollectionExpressions => "Usar expressões de coleção",
            Self::AutoProperty => "Usar propriedades automáticas",
            Self::InlineDeclaration => "Declarar variáveis 'out' no lugar",
            Self::CompoundAssignment => "Usar atribuição composta",
            Self::NullChecks => "Aplicar preferências de verificação de nulo",
            Self::PatternMatching => "Aplicar preferências de correspondência de padrões",
            Self::SwitchExpression => "Converter 'switch' em expressão",
            Self::IndexAndRange => "Usar operadores de índice e intervalo",
            Self::LocalFunction => "Usar função local em vez de lambda",
            Self::UsingStatement => "Usar declaração 'using' simples",
            Self::ConditionalExpression => "Aplicar preferências de expressão condicional",
            Self::UnusedVariables => "Remover variáveis não usadas",
            Self::Parentheses => "Aplicar preferências de parênteses",
            Self::ExpressionBody => "Aplicar preferências de corpo de expressão",
            Self::PrimaryConstructor => "Usar construtor primário",
            Self::Braces => "Adicionar chaves",
            Self::SortUsings => "Ordenar usings",
            Self::Format => "Formatar documento",
        }
    }

    /// The names of the server's providers. None for formatting, which is a request of its own.
    fn providers(self) -> &'static [&'static str] {
        match self {
            Self::RemoveUsings => &["RemoveUnnecessaryImports"],
            Self::Namespace => &["ConvertNamespace"],
            Self::Accessibility => &["AddOrRemoveAccessibilityModifiers"],
            Self::ModifierOrder => &["OrderModifiers"],
            Self::Readonly => {
                &["MakeFieldReadonly", "MakeStructReadOnly", "MakeStructMemberReadOnly"]
            }
            Self::Var => &["UseImplicitType", "UseExplicitType", "UseExplicitTypeForConst"],
            Self::This => &["SimplifyThisOrMe", "QualifyMemberAccess"],
            Self::Names => &[
                "SimplifyNames",
                "PreferFrameworkType",
                "UseInferredMemberName",
                "UseExplicitTupleName",
                "UseDefaultLiteral",
            ],
            Self::Casts => &["RemoveUnnecessaryCast"],
            Self::NewExpression => &["UseImplicitObjectCreation"],
            Self::Initializers => &["UseObjectInitializer", "UseCollectionInitializer"],
            Self::CollectionExpressions => &[
                "UseCollectionExpressionForArray",
                "UseCollectionExpressionForBuilder",
                "UseCollectionExpressionForCreate",
                "UseCollectionExpressionForEmpty",
                "UseCollectionExpressionForFluent",
                "UseCollectionExpressionForNew",
                "UseCollectionExpressionForStackAlloc",
            ],
            Self::AutoProperty => &["UseAutoProperty"],
            Self::InlineDeclaration => &["InlineDeclaration"],
            Self::CompoundAssignment => &["UseCompoundAssignment", "UseCompoundCoalesceAssignment"],
            Self::NullChecks => &[
                "UseCoalesceExpressionForTernaryConditionalCheck",
                "UseCoalesceExpressionForNullableTernaryConditionalCheck",
                "UseCoalesceExpressionForIfNullStatementCheck",
                "UseNullPropagation",
                "UseIsNullCheck",
                "UseIsNullCheckForReferenceEquals",
                "UseIsNullCheckForCastAndEqualityOperator",
                "UseThrowExpression",
            ],
            Self::PatternMatching => &[
                "UsePatternMatchingAsAndNullCheck",
                "UsePatternMatchingAsAndMemberAccess",
                "UsePatternMatchingIsAndCastCheck",
                "UsePatternMatchingIsAndCastCheckWithoutName",
                "UsePatternCombinators",
                "UseNotPattern",
                "UseIsNotExpression",
            ],
            Self::SwitchExpression => &["ConvertSwitchStatementToExpression"],
            Self::IndexAndRange => &["UseIndexOperator", "UseRangeOperator"],
            Self::LocalFunction => &["UseLocalFunction", "MakeLocalFunctionStatic"],
            Self::UsingStatement => &["UseSimpleUsingStatement"],
            Self::ConditionalExpression => {
                &["UseConditionalExpressionForAssignment", "UseConditionalExpressionForReturn"]
            }
            Self::UnusedVariables => &["RemoveUnusedVariable"],
            Self::Parentheses => &["AddRequiredParentheses", "RemoveUnnecessaryParentheses"],
            Self::ExpressionBody => &["UseExpressionBody", "UseExpressionBodyForLambda"],
            Self::PrimaryConstructor => &["UsePrimaryConstructor"],
            Self::Braces => &["AddBraces"],
            Self::SortUsings => &["OrganizeImports"],
            Self::Format => &[],
        }
    }
}

/// "Perfil 1" and "Perfil 2", which one the broom runs, and whether saving runs the first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CleanupOptions {
    pub profiles: [Vec<Fixer>; 2],
    pub active: usize,
    pub on_save: bool,
}

impl Default for CleanupOptions {
    /// The first only does what nobody argues about. The second also follows the preferences of
    /// the `.editorconfig`, but leaves out `var`: without a rule, .NET prefers the explicit type.
    fn default() -> Self {
        let first = vec![Fixer::RemoveUsings, Fixer::SortUsings, Fixer::Format];
        let second = [
            Fixer::RemoveUsings,
            Fixer::Accessibility,
            Fixer::ModifierOrder,
            Fixer::Readonly,
            Fixer::This,
            Fixer::Names,
            Fixer::Casts,
            Fixer::Braces,
            Fixer::SortUsings,
            Fixer::Format,
        ];
        Self { profiles: [first, second.to_vec()], active: 0, on_save: false }
    }
}

impl CleanupOptions {
    pub fn active(&self) -> &[Fixer] {
        &self.profiles[self.active.min(1)]
    }
}

/// Whether a tool wrote the file, and would write over any change.
pub fn is_generated(path: &Path, text: &str) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let start = text.lines().take_while(|line| line.starts_with("//") || line.trim().is_empty());
    [".g.cs", ".g.i.cs", ".generated.cs", ".designer.cs"].iter().any(|end| name.ends_with(end))
        || start.into_iter().any(|line| line.contains("<auto-generated"))
}

/// A fix the server offers somewhere in the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Fix {
    /// What to pass to `codeAction/resolve`.
    pub action: Value,
    everywhere: Option<Value>,
}

impl Fix {
    /// The parameters of `codeAction/resolveFixAll`, given the `WorkspaceEdit` of the fix itself.
    /// `None` when it has no version for the whole file.
    pub fn everywhere(&self, edit: &Value) -> Option<Value> {
        let all = self.everywhere.as_ref()?;
        let line = |at: &Value| at["line"].as_u64();
        let changes = edit["documentChanges"].as_array()?.iter();
        let edits = || changes.clone().flat_map(|it| it["edits"].as_array().into_iter().flatten());
        let first = edits().filter_map(|it| line(&it["range"]["start"])).min()?;
        let last = edits().filter_map(|it| line(&it["range"]["end"])).max()?;
        let mut data = all["data"].clone();
        data["Range"] = json!({
            "start": {"line": first, "character": 0},
            "end": {"line": last + 1, "character": 0},
        });
        Some(json!({"title": all["title"], "data": data, "scope": "Document"}))
    }
}

/// A cleanup of one file, step by step: what the server offers changes after each one.
#[derive(Debug, Clone)]
pub struct Cleanup {
    fixers: Vec<Fixer>,
    done: HashSet<(String, String)>,
}

impl Cleanup {
    pub fn new(fixers: &[Fixer]) -> Self {
        let fixers = Fixer::ALL.into_iter().filter(|it| fixers.contains(it)).collect();
        Self { fixers, done: HashSet::new() }
    }

    /// Whether it ends with `textDocument/formatting`.
    pub fn formats(&self) -> bool {
        self.fixers.contains(&Fixer::Format)
    }

    /// Whether there is something besides the formatting to ask the server for.
    pub fn fixes(&self) -> bool {
        self.fixers.iter().any(|it| *it != Fixer::Format)
    }

    /// The next fix among the `codeAction`s of the whole file. The same one never comes twice.
    pub fn next(&mut self, actions: &Value) -> Option<Fix> {
        let actions = actions.as_array()?;
        for fixer in &self.fixers {
            let wanted = match fixer {
                Fixer::SortUsings => "refactor",
                _ => "quickfix",
            };
            for action in actions {
                let data = &action["data"];
                if action["kind"] != wanted || !data["FixAllFlavors"].is_null() {
                    continue;
                }
                let Some(provider) = provider(data, fixer.providers()) else { continue };
                let title = action["title"].as_str().unwrap_or_default();
                if !self.done.insert((provider.to_owned(), title.to_owned())) {
                    continue;
                }
                let everywhere = actions.iter().find(|it| {
                    let all = &it["data"];
                    all["CustomTags"] == data["CustomTags"]
                        && all["CodeActionPath"] == data["CodeActionPath"]
                        && has_document(&all["FixAllFlavors"])
                });
                return Some(Fix { action: action.clone(), everywhere: everywhere.cloned() });
            }
        }
        None
    }
}

fn provider<'a>(data: &'a Value, names: &[&str]) -> Option<&'a str> {
    let mut tags = data["CustomTags"].as_array()?.iter().filter_map(Value::as_str);
    tags.find(|tag| names.contains(tag))
}

fn has_document(flavors: &Value) -> bool {
    flavors.as_array().is_some_and(|flavors| flavors.iter().any(|flavor| flavor == "Document"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Copied from what Roslyn 5.13 answers, without the fields that are not read.
    fn action(title: &str, kind: &str, provider: &str) -> [Value; 2] {
        let data = |flavors: Value| {
            json!({
                "CustomTags": [provider],
                "CodeActionPath": [title],
                "FixAllFlavors": flavors,
                "Range": {"start": {"line": 0, "character": 0}, "end": {"line": 9, "character": 0}},
            })
        };
        let all = json!(["Document", "Project", "Solution"]);
        [
            json!({"title": title, "kind": kind, "data": data(Value::Null)}),
            json!({"title": format!("Fix All: {title}"), "kind": kind, "data": data(all)}),
        ]
    }

    fn offered() -> Value {
        let actions = [
            action("Sort Usings", "refactor", "OrganizeImports"),
            action("Encapsulate field", "refactor", "Encapsulate Field"),
            action("Add braces", "quickfix", "AddBraces"),
            action("Use block body", "refactor", "UseExpressionBody"),
            action("Remove unnecessary usings", "quickfix", "RemoveUnnecessaryImports"),
        ];
        Value::Array(actions.concat())
    }

    #[test]
    fn takes_what_the_profile_has_in_a_fixed_order_and_once() {
        let profile =
            [Fixer::SortUsings, Fixer::Braces, Fixer::RemoveUsings, Fixer::ExpressionBody];
        let mut cleanup = Cleanup::new(&profile);
        let mut titles = Vec::new();
        while let Some(fix) = cleanup.next(&offered()) {
            titles.push(fix.action["title"].as_str().unwrap().to_owned());
        }
        assert_eq!(titles, ["Remove unnecessary usings", "Add braces", "Sort Usings"]);
        assert!(cleanup.fixes() && !cleanup.formats());
        let only_format = Cleanup::new(&[Fixer::Format]);
        assert!(!only_format.fixes() && only_format.formats());
    }

    #[test]
    fn fix_all_asks_about_the_lines_of_the_first_change() {
        let fix = Cleanup::new(&[Fixer::Braces]).next(&offered()).unwrap();
        let range = json!({
            "start": {"line": 4, "character": 8},
            "end": {"line": 5, "character": 2},
        });
        let edit = json!({"documentChanges": [{"edits": [{"range": range, "newText": "{"}]}]});
        let asked = fix.everywhere(&edit).unwrap();
        assert_eq!(asked["title"], "Fix All: Add braces");
        assert_eq!(asked["scope"], "Document");
        assert_eq!(
            asked["data"]["Range"],
            json!({"start": {"line": 4, "character": 0}, "end": {"line": 6, "character": 0}})
        );
        assert_eq!(fix.everywhere(&json!({"documentChanges": []})), None);
    }

    #[test]
    fn a_fix_without_a_version_for_the_file_runs_alone() {
        let [single, _] = action("Add braces", "quickfix", "AddBraces");
        let fix = Cleanup::new(&[Fixer::Braces]).next(&json!([single])).unwrap();
        let start = json!({"line": 1, "character": 0});
        let edits = json!([{"range": {"start": start, "end": start}, "newText": ""}]);
        assert_eq!(fix.everywhere(&json!({"documentChanges": [{"edits": edits}]})), None);
    }

    #[test]
    fn every_fixer_has_a_label_and_its_own_providers() {
        let labels: HashSet<_> = Fixer::ALL.iter().map(|it| it.label()).collect();
        assert_eq!(labels.len(), Fixer::ALL.len());
        let providers: Vec<_> = Fixer::ALL.iter().flat_map(|it| it.providers()).collect();
        assert_eq!(providers.iter().collect::<HashSet<_>>().len(), providers.len());
        assert!(Fixer::ALL.iter().all(|it| it.providers().is_empty() == (*it == Fixer::Format)));
    }

    #[test]
    fn leaves_generated_files_alone() {
        let generated = |name: &str, text: &str| is_generated(Path::new(name), text);
        assert!(generated("Loja/Form1.Designer.cs", ""));
        assert!(generated("Contexto.cs", "\n// <auto-generated />\nclass A;"));
        assert!(!generated("Venda.cs", "class A;\n// <auto-generated />"));
    }

    #[test]
    fn profiles_are_saved_by_name() {
        let options = CleanupOptions::default();
        assert_eq!(options.active(), [Fixer::RemoveUsings, Fixer::SortUsings, Fixer::Format]);
        assert!(!options.on_save && !options.profiles[1].contains(&Fixer::Var));
        let json = r#"{"profiles":[["var","format"],[]],"active":1}"#;
        let read: CleanupOptions = serde_json::from_str(json).unwrap();
        assert_eq!(read.profiles[0], [Fixer::Var, Fixer::Format]);
        assert!(read.active().is_empty());
        let again: CleanupOptions =
            serde_json::from_str(&serde_json::to_string(&read).unwrap()).unwrap();
        assert_eq!(again, read);
    }
}
