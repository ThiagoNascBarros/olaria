//! The preferences of the `.editorconfig` designer (OLARIA-044), as in Visual Studio: the name of
//! each one, what it can be, how the code looks with it and what .NET does without it.

use std::{fs, path::Path};

use crate::editing::editorconfig_edit::{get, keys, set, split_severity};

/// The tab of the designer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Whitespace,
    CodeStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub value: &'static str,
    pub label: &'static str,
    /// Code written this way. Empty when there is nothing to see.
    pub example: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preference {
    pub page: Page,
    pub group: &'static str,
    pub key: &'static str,
    pub title: &'static str,
    /// The rule that reports what does not follow it. Empty for what only the formatter reads.
    pub rule: &'static str,
    /// What applies when no file says anything. Empty when it depends on the file.
    pub default: &'static str,
    pub choices: &'static [Choice],
}

const fn choice(value: &'static str, label: &'static str, example: &'static str) -> Choice {
    Choice { value, label, example }
}

const fn preference(
    page: Page,
    group: &'static str,
    key: &'static str,
    title: &'static str,
    rule: &'static str,
    default: &'static str,
    choices: &'static [Choice],
) -> Preference {
    Preference { page, group, key, title, rule, default, choices }
}

/// How much a rule shows up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    None,
    /// Only in the quick actions.
    Silent,
    Suggestion,
    Warning,
    Error,
}

impl Severity {
    pub const ALL: [Self; 5] =
        [Self::Silent, Self::Suggestion, Self::Warning, Self::Error, Self::None];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Nenhum",
            Self::Silent => "Somente refatoração",
            Self::Suggestion => "Sugestão",
            Self::Warning => "Aviso",
            Self::Error => "Erro",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Silent => "silent",
            Self::Suggestion => "suggestion",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }

    fn read(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "refactoring" => Some(Self::Silent),
            text => Self::ALL.into_iter().find(|it| it.key() == text),
        }
    }
}

/// What a file says about a preference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    /// Also when it is none of the choices, as it may be right for a newer version.
    pub value: String,
    pub severity: Option<Severity>,
    /// Whether the file says it, or it is what .NET does by itself.
    pub written: bool,
}

impl Preference {
    pub fn read(&self, text: &str) -> Setting {
        let default = |value: &str, written| Setting {
            value: value.to_owned(),
            severity: (!self.rule.is_empty()).then_some(Severity::Silent),
            written,
        };
        let Some(written) = get(text, self.key) else { return default(self.default, false) };
        let (value, severity) = split_severity(written);
        let severity = severity.and_then(Severity::read);
        let rule = || severity_of(text, self.rule);
        let mut setting = default(value, true);
        if let Some(severity) = severity.or_else(rule) {
            setting.severity = Some(severity);
        }
        setting
    }

    /// Another value. The severity stays as it was written.
    pub fn value_change(&self, text: &str, value: &str) -> Change {
        let severity = get(text, self.key).and_then(|it| split_severity(it).1);
        let value = match severity {
            Some(severity) => format!("{value}:{severity}"),
            None => value.to_owned(),
        };
        Change { key: self.key.to_owned(), value: Some(value) }
    }

    /// Another severity, next to the value, where Visual Studio writes it.
    pub fn severity_change(&self, text: &str, severity: Severity) -> Change {
        let value = format!("{}:{}", self.read(text).value, severity.key());
        Change { key: self.key.to_owned(), value: Some(value) }
    }

    pub fn choice(&self, value: &str) -> Option<&Choice> {
        self.choices.iter().find(|choice| choice.value.eq_ignore_ascii_case(value))
    }
}

/// `dotnet_diagnostic.<rule>.severity`.
pub fn severity_of(text: &str, rule: &str) -> Option<Severity> {
    get(text, &severity_key(rule)).and_then(Severity::read)
}

/// `None` leaves the rule as .NET has it.
pub fn rule_change(rule: &str, severity: Option<Severity>) -> Change {
    Change { key: severity_key(rule), value: severity.map(|it| it.key().to_owned()) }
}

/// One key of the file written, or taken away with `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub key: String,
    pub value: Option<String>,
}

impl Change {
    pub fn apply(&self, text: &str) -> String {
        set(text, &self.key, self.value.as_deref())
    }

    /// What takes it back, given the file before it.
    pub fn undo(&self, before: &str) -> Self {
        Self { key: self.key.clone(), value: get(before, &self.key).map(str::to_owned) }
    }
}

fn severity_key(rule: &str) -> String {
    format!("dotnet_diagnostic.{rule}.severity")
}

/// A rule of the "Analisadores" tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    /// In English, as the SDK writes it. Empty for a rule only the file mentions.
    pub title: String,
}

/// The rules in a `.globalconfig` of the SDK, which has a line `# CA1000: Title` before each.
pub fn rules(global_config: &str) -> Vec<Rule> {
    let entry = |line: &str| {
        let (id, title) = line.strip_prefix("# ")?.split_once(": ")?;
        let is_id = id.starts_with(|c: char| c.is_ascii_uppercase())
            && id.ends_with(|c: char| c.is_ascii_digit())
            && id.chars().all(|c| c.is_ascii_alphanumeric());
        is_id.then(|| Rule { id: id.to_owned(), title: title.trim().to_owned() })
    };
    global_config.lines().filter_map(entry).collect()
}

/// The rules that come with the newest SDK in `dotnet_root`: those of the language and those of .NET.
pub fn sdk_rules(dotnet_root: &Path) -> Vec<Rule> {
    let version = |name: &str| -> Option<Vec<u32>> {
        name.split(['.', '-']).take(3).map(|part| part.parse().ok()).collect()
    };
    let folders = fs::read_dir(dotnet_root.join("sdk")).into_iter().flatten().flatten();
    let newest = folders
        .filter_map(|it| Some((version(&it.file_name().to_string_lossy())?, it.path())))
        .max();
    let Some((version, folder)) = newest else { return Vec::new() };
    let sdk = folder.join("Sdks/Microsoft.NET.Sdk");
    let major = version.first().copied().unwrap_or_default();
    let files = [
        sdk.join("codestyle/cs/build/config/analysislevelstyle_all.globalconfig"),
        sdk.join(format!("analyzers/build/config/analysislevel_{major}_all.globalconfig")),
    ];
    files
        .iter()
        .filter_map(|file| fs::read_to_string(file).ok())
        .flat_map(|it| rules(&it))
        .collect()
}

/// The rules of the SDK and, first, those the file mentions that it does not have.
pub fn rules_for(text: &str, sdk: &[Rule]) -> Vec<Rule> {
    let mentioned = keys(text, "dotnet_diagnostic.").into_iter().filter_map(|(key, _)| {
        let id = key.get("dotnet_diagnostic.".len()..)?.strip_suffix(".severity")?;
        let known = sdk.iter().any(|rule| rule.id.eq_ignore_ascii_case(id));
        (!known).then(|| Rule { id: id.to_owned(), title: String::new() })
    });
    mentioned.chain(sdk.iter().cloned()).collect()
}

/// A naming convention, which the designer only shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamingRule {
    pub name: String,
    pub symbols: String,
    pub style: String,
    pub severity: Option<Severity>,
}

pub fn naming_rules(text: &str) -> Vec<NamingRule> {
    const PREFIX: &str = "dotnet_naming_rule.";
    let mut rules: Vec<NamingRule> = Vec::new();
    for (key, value) in keys(text, PREFIX) {
        let Some((name, field)) = key[PREFIX.len()..].split_once('.') else { continue };
        let index = rules.iter().position(|rule| rule.name == name).unwrap_or_else(|| {
            let (symbols, style) = Default::default();
            rules.push(NamingRule { name: name.to_owned(), symbols, style, severity: None });
            rules.len() - 1
        });
        match field {
            "symbols" => rules[index].symbols = value.to_owned(),
            "style" => rules[index].style = value.to_owned(),
            "severity" => rules[index].severity = Severity::read(value),
            _ => {}
        }
    }
    rules
}

pub const CATALOG: [Preference; 70] = [
    preference(
        Page::CodeStyle,
        "Preferências de 'this.'",
        "dotnet_style_qualification_for_field",
        "Qualificar acesso a campo com 'this'",
        "IDE0009",
        "false",
        &[choice("true", "Sim", "this.total = 0;"), choice("false", "Não", "total = 0;")],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de 'this.'",
        "dotnet_style_qualification_for_property",
        "Qualificar acesso a propriedade com 'this'",
        "IDE0009",
        "false",
        &[choice("true", "Sim", "this.Id = 0;"), choice("false", "Não", "Id = 0;")],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de 'this.'",
        "dotnet_style_qualification_for_method",
        "Qualificar acesso a método com 'this'",
        "IDE0009",
        "false",
        &[choice("true", "Sim", "this.Somar();"), choice("false", "Não", "Somar();")],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de 'this.'",
        "dotnet_style_qualification_for_event",
        "Qualificar acesso a evento com 'this'",
        "IDE0009",
        "false",
        &[choice("true", "Sim", "this.Vendido += Ao;"), choice("false", "Não", "Vendido += Ao;")],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de tipo predefinido",
        "dotnet_style_predefined_type_for_locals_parameters_members",
        "Em locais, membros e parâmetros",
        "IDE0049",
        "true",
        &[
            choice("true", "Preferir tipo predefinido", "private int total;"),
            choice("false", "Preferir tipo da estrutura", "private Int32 total;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de tipo predefinido",
        "dotnet_style_predefined_type_for_member_access",
        "Em expressões de acesso a membro",
        "IDE0049",
        "true",
        &[
            choice("true", "Preferir tipo predefinido", "var maior = int.MaxValue;"),
            choice("false", "Preferir tipo da estrutura", "var maior = Int32.MaxValue;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de 'var'",
        "csharp_style_var_for_built_in_types",
        "Para tipos internos",
        "IDE0007",
        "false",
        &[
            choice("true", "Preferir 'var'", "var total = 5;"),
            choice("false", "Preferir tipo explícito", "int total = 5;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de 'var'",
        "csharp_style_var_when_type_is_apparent",
        "Quando o tipo é evidente",
        "IDE0007",
        "false",
        &[
            choice("true", "Preferir 'var'", "var venda = new Venda();"),
            choice("false", "Preferir tipo explícito", "Venda venda = new Venda();"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de 'var'",
        "csharp_style_var_elsewhere",
        "Em outros lugares",
        "IDE0007",
        "false",
        &[
            choice("true", "Preferir 'var'", "var venda = Buscar(id);"),
            choice("false", "Preferir tipo explícito", "Venda venda = Buscar(id);"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de bloco de código",
        "csharp_prefer_braces",
        "Preferir chaves",
        "IDE0011",
        "true",
        &[
            choice("true", "Sim", "if (vazio)\n{\n    return;\n}"),
            choice("when_multiline", "Quando em várias linhas", "if (vazio) return;"),
            choice("false", "Não", "if (vazio) return;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de bloco de código",
        "csharp_prefer_simple_using_statement",
        "Preferir instrução 'using' simples",
        "IDE0063",
        "true",
        &[
            choice("true", "Sim", "using var arquivo = Abrir();\nLer(arquivo);"),
            choice("false", "Não", "using (var arquivo = Abrir())\n{\n    Ler(arquivo);\n}"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de bloco de código",
        "csharp_style_namespace_declarations",
        "Declarações de namespace",
        "IDE0161",
        "block_scoped",
        &[
            choice(
                "file_scoped",
                "Com escopo de arquivo",
                "namespace Loja;\n\npublic class Venda;",
            ),
            choice(
                "block_scoped",
                "Com escopo de bloco",
                "namespace Loja\n{\n    public class Venda;\n}",
            ),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de bloco de código",
        "csharp_style_prefer_top_level_statements",
        "Preferir instruções de nível superior",
        "IDE0210",
        "true",
        &[
            choice("true", "Sim", "Console.WriteLine(\"Olá\");"),
            choice(
                "false",
                "Não",
                "class Program\n{\n    static void Main() => Console.WriteLine(\"Olá\");\n}",
            ),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de bloco de código",
        "csharp_style_prefer_primary_constructors",
        "Preferir construtores primários",
        "IDE0290",
        "true",
        &[
            choice("true", "Sim", "class Caixa(ILog log);"),
            choice(
                "false",
                "Não",
                "class Caixa\n{\n    private readonly ILog log;\n    public Caixa(ILog log) { this.log = log; }\n}",
            ),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de bloco de código",
        "csharp_using_directive_placement",
        "Local das diretivas 'using'",
        "IDE0065",
        "outside_namespace",
        &[
            choice(
                "outside_namespace",
                "Fora do namespace",
                "using System.Text;\n\nnamespace Loja;",
            ),
            choice(
                "inside_namespace",
                "Dentro do namespace",
                "namespace Loja;\n\nusing System.Text;",
            ),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de modificador",
        "dotnet_style_require_accessibility_modifiers",
        "Exigir modificadores de acessibilidade",
        "IDE0040",
        "for_non_interface_members",
        &[
            choice("for_non_interface_members", "Exceto em interfaces", "private int total;"),
            choice("always", "Sempre", "private int total;"),
            choice("omit_if_default", "Omitir se for o padrão", "int total;"),
            choice("never", "Nunca", "int total;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de modificador",
        "dotnet_style_readonly_field",
        "Preferir campos somente leitura",
        "IDE0044",
        "true",
        &[
            choice("true", "Sim", "private readonly int limite = 5;"),
            choice("false", "Não", "private int limite = 5;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de modificador",
        "csharp_prefer_static_local_function",
        "Preferir função local estática",
        "IDE0062",
        "true",
        &[
            choice("true", "Sim", "static int Dobro(int n) => n * 2;"),
            choice("false", "Não", "int Dobro(int n) => n * 2;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de modificador",
        "csharp_style_prefer_readonly_struct",
        "Preferir 'struct' somente leitura",
        "IDE0250",
        "true",
        &[
            choice("true", "Sim", "readonly struct Preco { }"),
            choice("false", "Não", "struct Preco { }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Membros com corpo de expressão",
        "csharp_style_expression_bodied_methods",
        "Em métodos",
        "IDE0022",
        "false",
        &[
            choice("true", "Sempre", "int Somar() => a + b;"),
            choice("when_on_single_line", "Quando couber em uma linha", "int Somar() => a + b;"),
            choice("false", "Nunca", "int Somar() { return a + b; }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Membros com corpo de expressão",
        "csharp_style_expression_bodied_constructors",
        "Em construtores",
        "IDE0021",
        "false",
        &[
            choice("true", "Sempre", "Venda(int id) => Id = id;"),
            choice(
                "when_on_single_line",
                "Quando couber em uma linha",
                "Venda(int id) => Id = id;",
            ),
            choice("false", "Nunca", "Venda(int id) { Id = id; }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Membros com corpo de expressão",
        "csharp_style_expression_bodied_operators",
        "Em operadores",
        "IDE0024",
        "false",
        &[
            choice("true", "Sempre", "operator +(A a, B b) => Somar(a, b);"),
            choice(
                "when_on_single_line",
                "Quando couber em uma linha",
                "operator +(A a, B b) => Somar(a, b);",
            ),
            choice("false", "Nunca", "operator +(A a, B b) { return Somar(a, b); }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Membros com corpo de expressão",
        "csharp_style_expression_bodied_properties",
        "Em propriedades",
        "IDE0025",
        "true",
        &[
            choice("true", "Sempre", "int Total => total;"),
            choice("when_on_single_line", "Quando couber em uma linha", "int Total => total;"),
            choice("false", "Nunca", "int Total { get { return total; } }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Membros com corpo de expressão",
        "csharp_style_expression_bodied_indexers",
        "Em indexadores",
        "IDE0026",
        "true",
        &[
            choice("true", "Sempre", "Item this[int i] => itens[i];"),
            choice(
                "when_on_single_line",
                "Quando couber em uma linha",
                "Item this[int i] => itens[i];",
            ),
            choice("false", "Nunca", "Item this[int i] { get { return itens[i]; } }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Membros com corpo de expressão",
        "csharp_style_expression_bodied_accessors",
        "Em acessadores",
        "IDE0027",
        "true",
        &[
            choice("true", "Sempre", "get => total;"),
            choice("when_on_single_line", "Quando couber em uma linha", "get => total;"),
            choice("false", "Nunca", "get { return total; }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Membros com corpo de expressão",
        "csharp_style_expression_bodied_lambdas",
        "Em lambdas",
        "IDE0053",
        "true",
        &[
            choice("true", "Sempre", "x => x.Total"),
            choice("when_on_single_line", "Quando couber em uma linha", "x => x.Total"),
            choice("false", "Nunca", "x => { return x.Total; }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Membros com corpo de expressão",
        "csharp_style_expression_bodied_local_functions",
        "Em funções locais",
        "IDE0061",
        "false",
        &[
            choice("true", "Sempre", "int Dobro(int n) => n * 2;"),
            choice(
                "when_on_single_line",
                "Quando couber em uma linha",
                "int Dobro(int n) => n * 2;",
            ),
            choice("false", "Nunca", "int Dobro(int n) { return n * 2; }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Correspondência de padrões",
        "csharp_style_pattern_matching_over_is_with_cast_check",
        "Preferir padrão a 'is' com conversão",
        "IDE0020",
        "true",
        &[
            choice("true", "Sim", "if (o is Venda v) { }"),
            choice("false", "Não", "if (o is Venda) { var v = (Venda)o; }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Correspondência de padrões",
        "csharp_style_pattern_matching_over_as_with_null_check",
        "Preferir padrão a 'as' com verificação de nulo",
        "IDE0019",
        "true",
        &[
            choice("true", "Sim", "if (o is Venda v) { }"),
            choice("false", "Não", "var v = o as Venda;\nif (v != null) { }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Correspondência de padrões",
        "csharp_style_prefer_switch_expression",
        "Preferir expressão 'switch'",
        "IDE0066",
        "true",
        &[
            choice("true", "Sim", "return dia switch { 1 => \"seg\", _ => \"\" };"),
            choice(
                "false",
                "Não",
                "switch (dia)\n{\n    case 1: return \"seg\";\n    default: return \"\";\n}",
            ),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Correspondência de padrões",
        "csharp_style_prefer_pattern_matching",
        "Preferir padrões combinados",
        "IDE0078",
        "true",
        &[choice("true", "Sim", "n is > 0 and < 10"), choice("false", "Não", "n > 0 && n < 10")],
    ),
    preference(
        Page::CodeStyle,
        "Correspondência de padrões",
        "csharp_style_prefer_not_pattern",
        "Preferir 'is not'",
        "IDE0083",
        "true",
        &[
            choice("true", "Sim", "if (o is not Venda) { }"),
            choice("false", "Não", "if (!(o is Venda)) { }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Verificação de nulo",
        "dotnet_style_coalesce_expression",
        "Preferir '??'",
        "IDE0029",
        "true",
        &[
            choice("true", "Sim", "var nome = a ?? b;"),
            choice("false", "Não", "var nome = a != null ? a : b;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Verificação de nulo",
        "dotnet_style_null_propagation",
        "Preferir '?.'",
        "IDE0031",
        "true",
        &[
            choice("true", "Sim", "var nome = cliente?.Nome;"),
            choice("false", "Não", "var nome = cliente == null ? null : cliente.Nome;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Verificação de nulo",
        "dotnet_style_prefer_is_null_check_over_reference_equality_method",
        "Preferir 'is null'",
        "IDE0041",
        "true",
        &[
            choice("true", "Sim", "if (o is null) { }"),
            choice("false", "Não", "if (ReferenceEquals(o, null)) { }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Verificação de nulo",
        "csharp_style_throw_expression",
        "Preferir expressão 'throw'",
        "IDE0016",
        "true",
        &[
            choice("true", "Sim", "nome = n ?? throw new Erro();"),
            choice("false", "Não", "if (n == null) { throw new Erro(); }\nnome = n;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Verificação de nulo",
        "csharp_style_conditional_delegate_call",
        "Preferir chamada condicional de delegado",
        "IDE1005",
        "true",
        &[
            choice("true", "Sim", "Vendido?.Invoke(this, e);"),
            choice("false", "Não", "if (Vendido != null) { Vendido(this, e); }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "dotnet_style_object_initializer",
        "Preferir inicializador de objeto",
        "IDE0017",
        "true",
        &[
            choice("true", "Sim", "var v = new Venda { Id = 1 };"),
            choice("false", "Não", "var v = new Venda();\nv.Id = 1;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "dotnet_style_prefer_collection_expression",
        "Preferir expressão de coleção",
        "IDE0300",
        "when_types_loosely_match",
        &[
            choice(
                "when_types_loosely_match",
                "Quando os tipos são compatíveis",
                "List<int> n = [1, 2];",
            ),
            choice(
                "when_types_exactly_match",
                "Quando os tipos são iguais",
                "List<int> n = [1, 2];",
            ),
            choice("never", "Nunca", "List<int> n = new() { 1, 2 };"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "csharp_style_implicit_object_creation_when_type_is_apparent",
        "Preferir 'new()' quando o tipo é evidente",
        "IDE0090",
        "true",
        &[
            choice("true", "Sim", "Venda v = new();"),
            choice("false", "Não", "Venda v = new Venda();"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "dotnet_style_prefer_auto_properties",
        "Preferir propriedades automáticas",
        "IDE0032",
        "true",
        &[
            choice("true", "Sim", "int Id { get; }"),
            choice("false", "Não", "private int id;\nint Id { get { return id; } }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "dotnet_style_prefer_compound_assignment",
        "Preferir atribuição composta",
        "IDE0054",
        "true",
        &[choice("true", "Sim", "total += 5;"), choice("false", "Não", "total = total + 5;")],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "dotnet_style_prefer_conditional_expression_over_assignment",
        "Preferir condicional a 'if' em atribuições",
        "IDE0045",
        "true",
        &[
            choice("true", "Sim", "var s = pago ? \"sim\" : \"não\";"),
            choice("false", "Não", "string s;\nif (pago) { s = \"sim\"; } else { s = \"não\"; }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "dotnet_style_prefer_conditional_expression_over_return",
        "Preferir condicional a 'if' em 'return'",
        "IDE0046",
        "true",
        &[
            choice("true", "Sim", "return pago ? \"sim\" : \"não\";"),
            choice("false", "Não", "if (pago) { return \"sim\"; } else { return \"não\"; }"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "csharp_style_inlined_variable_declaration",
        "Preferir declaração 'out' no lugar",
        "IDE0018",
        "true",
        &[
            choice("true", "Sim", "int.TryParse(s, out var n);"),
            choice("false", "Não", "int n;\nint.TryParse(s, out n);"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "csharp_style_prefer_index_operator",
        "Preferir operador de índice",
        "IDE0056",
        "true",
        &[
            choice("true", "Sim", "var fim = itens[^1];"),
            choice("false", "Não", "var fim = itens[itens.Length - 1];"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "csharp_style_prefer_range_operator",
        "Preferir operador de intervalo",
        "IDE0057",
        "true",
        &[
            choice("true", "Sim", "var resto = nome[1..];"),
            choice("false", "Não", "var resto = nome.Substring(1);"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "csharp_style_prefer_local_over_anonymous_function",
        "Preferir função local a função anônima",
        "IDE0039",
        "true",
        &[
            choice("true", "Sim", "int Dobro(int n) => n * 2;"),
            choice("false", "Não", "Func<int, int> dobro = n => n * 2;"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "dotnet_style_parentheses_in_arithmetic_binary_operators",
        "Parênteses em operadores aritméticos",
        "IDE0048",
        "always_for_clarity",
        &[
            choice("always_for_clarity", "Sempre, para clareza", "a + (b * c)"),
            choice("never_if_unnecessary", "Nunca, se desnecessário", "a + b * c"),
        ],
    ),
    preference(
        Page::CodeStyle,
        "Preferências de expressão",
        "dotnet_style_parentheses_in_other_binary_operators",
        "Parênteses em operadores lógicos",
        "IDE0048",
        "always_for_clarity",
        &[
            choice("always_for_clarity", "Sempre, para clareza", "a || (b && c)"),
            choice("never_if_unnecessary", "Nunca, se desnecessário", "a || b && c"),
        ],
    ),
    preference(
        Page::Whitespace,
        "Recuo e linhas",
        "indent_style",
        "Recuo",
        "",
        "space",
        &[choice("space", "Espaços", ""), choice("tab", "Tabulações", "")],
    ),
    preference(
        Page::Whitespace,
        "Recuo e linhas",
        "indent_size",
        "Tamanho do recuo",
        "",
        "4",
        &[choice("2", "2", ""), choice("4", "4", ""), choice("8", "8", "")],
    ),
    preference(
        Page::Whitespace,
        "Recuo e linhas",
        "end_of_line",
        "Fim de linha",
        "",
        "",
        &[choice("lf", "LF", ""), choice("crlf", "CRLF", "")],
    ),
    preference(
        Page::Whitespace,
        "Recuo e linhas",
        "insert_final_newline",
        "Terminar o arquivo com uma linha nova",
        "",
        "false",
        &[choice("true", "Sim", ""), choice("false", "Não", "")],
    ),
    preference(
        Page::Whitespace,
        "Recuo e linhas",
        "trim_trailing_whitespace",
        "Remover espaços no fim das linhas ao salvar",
        "",
        "false",
        &[choice("true", "Sim", ""), choice("false", "Não", "")],
    ),
    preference(
        Page::Whitespace,
        "Diretivas 'using'",
        "dotnet_sort_system_directives_first",
        "Colocar 'System' primeiro ao ordenar",
        "",
        "true",
        &[
            choice("true", "Sim", "using System;\nusing Acme;"),
            choice("false", "Não", "using Acme;\nusing System;"),
        ],
    ),
    preference(
        Page::Whitespace,
        "Diretivas 'using'",
        "dotnet_separate_import_directive_groups",
        "Separar grupos com uma linha em branco",
        "",
        "false",
        &[
            choice("true", "Sim", "using System;\n\nusing Acme;"),
            choice("false", "Não", "using System;\nusing Acme;"),
        ],
    ),
    preference(
        Page::Whitespace,
        "Novas linhas",
        "csharp_new_line_before_open_brace",
        "Chave de abertura em uma linha nova",
        "",
        "all",
        &[choice("all", "Sempre", "if (pago)\n{\n}"), choice("none", "Nunca", "if (pago) {\n}")],
    ),
    preference(
        Page::Whitespace,
        "Novas linhas",
        "csharp_new_line_before_else",
        "'else' em uma linha nova",
        "",
        "true",
        &[choice("true", "Sim", "}\nelse\n{"), choice("false", "Não", "} else\n{")],
    ),
    preference(
        Page::Whitespace,
        "Novas linhas",
        "csharp_new_line_before_catch",
        "'catch' em uma linha nova",
        "",
        "true",
        &[
            choice("true", "Sim", "}\ncatch (Exception)\n{"),
            choice("false", "Não", "} catch (Exception)\n{"),
        ],
    ),
    preference(
        Page::Whitespace,
        "Novas linhas",
        "csharp_new_line_before_finally",
        "'finally' em uma linha nova",
        "",
        "true",
        &[choice("true", "Sim", "}\nfinally\n{"), choice("false", "Não", "} finally\n{")],
    ),
    preference(
        Page::Whitespace,
        "Novas linhas",
        "csharp_new_line_before_members_in_object_initializers",
        "Membros do inicializador em linhas novas",
        "",
        "true",
        &[
            choice("true", "Sim", "new Venda()\n{\n    Id = 1,\n    Total = 2\n}"),
            choice("false", "Não", "new Venda()\n{\n    Id = 1, Total = 2\n}"),
        ],
    ),
    preference(
        Page::Whitespace,
        "Recuo de 'switch'",
        "csharp_indent_switch_labels",
        "Recuar rótulos 'case'",
        "",
        "true",
        &[
            choice("true", "Sim", "switch (dia)\n{\n    case 1:"),
            choice("false", "Não", "switch (dia)\n{\ncase 1:"),
        ],
    ),
    preference(
        Page::Whitespace,
        "Recuo de 'switch'",
        "csharp_indent_case_contents",
        "Recuar o conteúdo de 'case'",
        "",
        "true",
        &[
            choice("true", "Sim", "case 1:\n    Abrir();"),
            choice("false", "Não", "case 1:\nAbrir();"),
        ],
    ),
    preference(
        Page::Whitespace,
        "Espaçamento",
        "csharp_space_after_cast",
        "Espaço depois de uma conversão",
        "",
        "false",
        &[choice("true", "Sim", "(int) total"), choice("false", "Não", "(int)total")],
    ),
    preference(
        Page::Whitespace,
        "Espaçamento",
        "csharp_space_after_keywords_in_control_flow_statements",
        "Espaço depois de 'if', 'for' e 'while'",
        "",
        "true",
        &[choice("true", "Sim", "if (pago)"), choice("false", "Não", "if(pago)")],
    ),
    preference(
        Page::Whitespace,
        "Espaçamento",
        "csharp_space_between_method_declaration_parameter_list_parentheses",
        "Espaço dentro dos parênteses do método",
        "",
        "false",
        &[
            choice("true", "Sim", "void Somar( int a )"),
            choice("false", "Não", "void Somar(int a)"),
        ],
    ),
    preference(
        Page::Whitespace,
        "Espaçamento",
        "csharp_space_around_binary_operators",
        "Espaço em volta de operadores",
        "",
        "before_and_after",
        &[
            choice("before_and_after", "Antes e depois", "a + b"),
            choice("none", "Nenhum", "a+b"),
            choice("ignore", "Não mexer", "a +b"),
        ],
    ),
    preference(
        Page::Whitespace,
        "Quebra automática",
        "csharp_preserve_single_line_blocks",
        "Manter blocos em uma linha",
        "",
        "true",
        &[
            choice("true", "Sim", "int Id { get; set; }"),
            choice("false", "Não", "int Id\n{\n    get; set;\n}"),
        ],
    ),
    preference(
        Page::Whitespace,
        "Quebra automática",
        "csharp_preserve_single_line_statements",
        "Manter várias instruções na mesma linha",
        "",
        "true",
        &[choice("true", "Sim", "a = 1; b = 2;"), choice("false", "Não", "a = 1;\nb = 2;")],
    ),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn find(key: &str) -> &'static Preference {
        CATALOG.iter().find(|it| it.key == key).unwrap()
    }

    #[test]
    fn every_preference_is_complete() {
        let keys: HashSet<_> = CATALOG.iter().map(|it| it.key).collect();
        assert_eq!(keys.len(), CATALOG.len());
        for preference in &CATALOG {
            let key = preference.key;
            assert!(preference.choices.len() > 1, "{key}");
            assert!(
                preference.default.is_empty() || preference.choice(preference.default).is_some(),
                "{key}"
            );
            assert_eq!(preference.page == Page::Whitespace, preference.rule.is_empty(), "{key}");
        }
    }

    #[test]
    fn reads_the_value_and_where_it_comes_from() {
        let var = find("csharp_style_var_for_built_in_types");
        let default = var.read("[*.cs]\n");
        assert_eq!((default.value.as_str(), default.written), ("false", false));
        assert_eq!(default.severity, Some(Severity::Silent));
        let read = var.read("[*.cs]\ncsharp_style_var_for_built_in_types = true:warning\n");
        assert_eq!((read.value.as_str(), read.written), ("true", true));
        assert_eq!(read.severity, Some(Severity::Warning));
        // The newer way, by the rule.
        let text = "[*.cs]\ncsharp_style_var_for_built_in_types = true\n\
            dotnet_diagnostic.IDE0007.severity = error\n";
        assert_eq!(var.read(text).severity, Some(Severity::Error));
        assert_eq!(find("indent_size").read("[*]\nindent_size = 3\n").value, "3");
        assert_eq!(find("indent_size").read("").severity, None);
    }

    #[test]
    fn value_and_severity_change_apart() {
        let var = find("csharp_style_var_elsewhere");
        let text = var.severity_change("[*.cs]\n", Severity::Suggestion).apply("[*.cs]\n");
        assert_eq!(text, "[*.cs]\ncsharp_style_var_elsewhere = false:suggestion\n");
        let change = var.value_change(&text, "true");
        let changed = change.apply(&text);
        assert_eq!(changed, "[*.cs]\ncsharp_style_var_elsewhere = true:suggestion\n");
        assert_eq!(change.undo(&text).apply(&changed), text);
        let change = var.value_change("[*.cs]\n", "true");
        assert_eq!(change.value.as_deref(), Some("true"));
        assert_eq!(change.undo("[*.cs]\n").apply(&change.apply("[*.cs]\n")), "[*.cs]\n");
    }

    #[test]
    fn lists_the_rules_of_the_sdk_and_of_the_file() {
        let sdk = "# NOTE: Requires **VS2019 16.7** or later\n\n# Rules from '10.0' release\n\
            # CA1000: Do not declare static members on generic types\n\
            dotnet_diagnostic.CA1000.severity = warning\n\n# CA1822: Mark members as static\n";
        let sdk = rules(sdk);
        assert_eq!(sdk.iter().map(|it| it.id.as_str()).collect::<Vec<_>>(), ["CA1000", "CA1822"]);
        assert_eq!(sdk[1].title, "Mark members as static");
        let text = "[*.cs]\ndotnet_diagnostic.ca1822.severity = none\n\
            dotnet_diagnostic.SA1200.severity = warning\n";
        let all = rules_for(text, &sdk);
        assert_eq!(
            all.iter().map(|it| it.id.as_str()).collect::<Vec<_>>(),
            ["SA1200", "CA1000", "CA1822"]
        );
        assert_eq!(severity_of(text, "CA1822"), Some(Severity::None));
        assert_eq!(severity_of(text, "CA1000"), None);
        let changed = rule_change("CA1000", Some(Severity::Error)).apply(text);
        assert_eq!(severity_of(&changed, "CA1000"), Some(Severity::Error));
        assert_eq!(rule_change("CA1000", None).apply(&changed), text);
    }

    #[test]
    fn finds_the_rules_of_the_newest_sdk() {
        let root = tempfile::tempdir().unwrap();
        let write = |version: &str, file: &str, text: &str| {
            let file =
                root.path().join("sdk").join(version).join("Sdks/Microsoft.NET.Sdk").join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        write("9.0.300", "analyzers/build/config/analysislevel_9_all.globalconfig", "# CA1: Old\n");
        let config = "analyzers/build/config/analysislevel_10_all.globalconfig";
        write("10.0.116", config, "# CA2: New\n");
        let style = "codestyle/cs/build/config/analysislevelstyle_all.globalconfig";
        write("10.0.116", style, "# IDE0005: Using\n");
        let ids: Vec<_> = sdk_rules(root.path()).into_iter().map(|it| it.id).collect();
        assert_eq!(ids, ["IDE0005", "CA2"]);
        assert!(sdk_rules(Path::new("/nao/existe")).is_empty());
    }

    #[test]
    fn puts_the_naming_rules_together() {
        let text = "[*.cs]\ndotnet_naming_rule.interfaces.severity = warning\n\
            dotnet_naming_rule.interfaces.symbols = interface\n\
            dotnet_naming_rule.interfaces.style = begins_with_i\n\
            dotnet_naming_style.begins_with_i.required_prefix = I\n";
        let rule = NamingRule {
            name: "interfaces".into(),
            symbols: "interface".into(),
            style: "begins_with_i".into(),
            severity: Some(Severity::Warning),
        };
        assert_eq!(naming_rules(text), [rule]);
    }
}
